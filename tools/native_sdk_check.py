#!/usr/bin/env python3
"""Type-check, unit-test and lint native `.smod` sources against the pinned Starling `mod_api`.

Starling's on-device Compile v2 builds native mods against `crates/sunrise-mod-api` of the exact
APK commit (`starling.json: target.commit`). That API crate and its generator are pure Rust, so CI
can catch `mod_api` import/type/hook-signature drift before a package ever reaches a phone:

    python3 tools/native_sdk_check.py plan
    python3 tools/native_sdk_check.py stage --starling-src /path/to/starling --out /tmp/native-stage
    python3 tools/native_sdk_check.py run                 # fetches the pinned tarball, checks every native mod
    python3 tools/native_sdk_check.py run --starling-src /path/to/starling --work /tmp/native-work

Only a staged copy under `--out` / `--work` has its `sunrise-mod-api` path rewritten; files under
`mods/<id>/` are opened read-only. Uses Python 3.11+ stdlib alone (plus `cargo` for `run`).
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path, PurePosixPath
import posixpath
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from urllib.parse import urlparse
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
import ci_annotate  # noqa: E402

CANONICAL_API_PATH = ".sunrise/sdk/api/crates/sunrise-mod-api"
STAMP_FILE = ".starling-commit"
MAX_ARCHIVE_BYTES = 256 << 20
MAX_UNPACKED_BYTES = 1536 << 20
MAX_MEMBER_BYTES = 64 << 20
MAX_MEMBERS = 80_000
DOWNLOAD_TIMEOUT = 120
HEX40_RE = re.compile(r"^[0-9a-f]{40}$")
REPO_PART_RE = re.compile(r"^[A-Za-z0-9_.-]+$")
DEP_SECTIONS = ("dependencies", "dev-dependencies", "build-dependencies")
# Clippy 1.100 widened the purely stylistic `question_mark` lint to `let ... else { return None; }`.
# Allowing only that style lint keeps already-shipped, phone-verified frozen mods (e.g.
# infinite_trades v0.1.0) byte-identical across stable-Clippy bumps while every correctness,
# suspicious, complexity and perf lint stays denied via `-D warnings`.
CLIPPY_ARGS = ("-D", "warnings", "-A", "clippy::question_mark")
# GitHub's UI highlights ~10 error annotations per step; keep 12 full frames + an overflow
# notice that lists every remaining `path:line:col: message` so nothing hides behind the cap.
MAX_ANNOTATIONS_PER_MOD = 12
DIAG_START_RE = re.compile(r"(?m)^(?:error(?:\[[^\]]+\])?: |---- .+ stdout ----|thread '[^']+' panicked )")
DIAG_SKIP_RE = re.compile(r"^error: (?:aborting due to|could not compile |\d+ warnings? emitted)")
DIAG_CODE_RE = re.compile(r"^error(\[[^\]]+\])?: ([^\n]+)")


class CheckError(RuntimeError):
    """Invalid pin, unsafe source tree, or an invalid staged manifest."""


@dataclass(frozen=True)
class Pin:
    commit: str
    game: str
    owner_repo: str
    release_name: str

    @property
    def short(self) -> str:
        return self.commit[:7]

    @property
    def tarball_url(self) -> str:
        return f"https://codeload.github.com/{self.owner_repo}/tar.gz/{self.commit}"


@dataclass(frozen=True)
class NativeMod:
    mod_id: str
    mod_dir: Path


@dataclass(frozen=True)
class StagedMod:
    mod_id: str
    source_dir: Path
    stage_dir: Path


def load_pin(root: Path = ROOT) -> Pin:
    cfg = json.loads((root / "starling.json").read_text(encoding="utf-8"))
    target = cfg.get("target") or {}
    commit = str(target.get("commit", "")).lower()
    game = str(target.get("game", "")).strip()
    release_name = str(target.get("release_name", "")).strip()
    upstream = str(target.get("upstream", "")).strip()
    if not HEX40_RE.match(commit):
        raise CheckError(f"starling.json target.commit must be 40 lowercase hex: {commit!r}")
    if not game:
        raise CheckError("starling.json target.game is empty")
    parsed = urlparse(upstream)
    parts = [p for p in parsed.path.strip("/").removesuffix(".git").split("/") if p]
    if (
        parsed.scheme != "https"
        or parsed.netloc.lower() != "github.com"
        or parsed.query
        or parsed.fragment
        or len(parts) != 2
        or not all(REPO_PART_RE.match(p) and p not in (".", "..") for p in parts)
    ):
        raise CheckError(f"starling.json target.upstream must be https://github.com/<owner>/<repo>: {upstream!r}")
    return Pin(commit=commit, game=game, owner_repo="/".join(parts), release_name=release_name)


def _iter_dep_specs(cargo: dict, table: str):
    for section in DEP_SECTIONS:
        for name, spec in (cargo.get(section) or {}).items():
            yield f"{section}.{name}", name, spec
    for target_name, target_table in (cargo.get("target") or {}).items():
        for section in DEP_SECTIONS:
            for name, spec in (target_table.get(section) or {}).items():
                yield f"target.{target_name}.{section}.{name}", name, spec


def discover_native_mods(root: Path = ROOT, pin: Pin | None = None, only: list[str] | None = None) -> list[NativeMod]:
    pin = pin or load_pin(root)
    mods_root = root / "mods"
    wanted = set(only or [])
    found: list[NativeMod] = []
    overrides = json.loads((root / "starling.json").read_text(encoding="utf-8")).get("mod_targets", {})
    for manifest_path in sorted(mods_root.glob("*/sunrise-mod.toml")):
        mod_dir = manifest_path.parent
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
        native = manifest.get("native")
        if not isinstance(native, dict):
            continue
        mod_id = str(manifest.get("id", ""))
        if mod_id != mod_dir.name:
            raise CheckError(f"{manifest_path}: id {mod_id!r} does not match folder {mod_dir.name!r}")
        if mod_id in overrides and overrides[mod_id]["commit"] != pin.commit and mod_id not in wanted:
            if native.get("sunrise") != overrides[mod_id]["commit"] or native.get("game") != overrides[mod_id]["game"]:
                raise CheckError(f"mods/{mod_id}: native pin does not match its explicit alternate target")
            continue  # Checked by that target's workflow job.
        if str(native.get("sunrise", "")).lower() != pin.commit:
            raise CheckError(
                f"mods/{mod_id}/sunrise-mod.toml pins sunrise {native.get('sunrise')!r}, "
                f"expected starling.json {pin.commit} (run `python3 tools/smod.py check --all --strict-pin`)"
            )
        if str(native.get("game", "")) != pin.game:
            raise CheckError(f"mods/{mod_id}: native.game {native.get('game')!r} != starling.json {pin.game!r}")
        for extra in ("mixins", "module", "bridge", "loop"):
            if extra in native:
                raise CheckError(
                    f"mods/{mod_id}: [native.{extra}] needs the full prebuilt-game link path; "
                    "host cargo check supports plain mod_api::Hooks native mods"
                )
        cargo_path = mod_dir / "Cargo.toml"
        if not cargo_path.is_file():
            raise CheckError(f"mods/{mod_id}: native mod has no Cargo.toml")
        cargo = tomllib.loads(cargo_path.read_text(encoding="utf-8"))
        api_specs = [
            (label, spec)
            for label, name, spec in _iter_dep_specs(cargo, "dependencies")
            if name == "sunrise-mod-api" or (isinstance(spec, dict) and spec.get("package") == "sunrise-mod-api")
        ]
        if label_not_exact := [
            label for label, spec in api_specs
            if not isinstance(spec, dict) or spec.get("path") != CANONICAL_API_PATH
        ]:
            raise CheckError(
                f"mods/{mod_id}/Cargo.toml: {', '.join(label_not_exact)} must keep "
                f'path = "{CANONICAL_API_PATH}" so Compile v2 can substitute its SDK'
            )
        if not any(label == "dependencies.sunrise-mod-api" for label, _ in api_specs):
            raise CheckError(f"mods/{mod_id}/Cargo.toml: missing dependencies.sunrise-mod-api")
        for label, name, spec in _iter_dep_specs(cargo, "dependencies"):
            if name == "sunrise-mod-api" or (isinstance(spec, dict) and spec.get("package") == "sunrise-mod-api"):
                continue
            if isinstance(spec, dict) and "path" in spec:
                rel = PurePosixPath(str(spec["path"]).replace("\\", "/"))
                if rel.is_absolute() or ".." in rel.parts or "\\" in str(spec["path"]):
                    raise CheckError(f"mods/{mod_id}: {label} escapes the package: {spec['path']!r}")
                if not (mod_dir / rel).exists():
                    raise CheckError(f"mods/{mod_id}: {label} path does not exist: {spec['path']!r}")
        if not wanted or mod_id in wanted:
            found.append(NativeMod(mod_id=mod_id, mod_dir=mod_dir))
    missing = wanted - {m.mod_id for m in found}
    if missing:
        raise CheckError(f"unknown or non-native mod(s): {', '.join(sorted(missing))}")
    if not found:
        raise CheckError("no native mods selected")
    return found


def validate_starling_tree(starling_src: Path, pin: Pin | None = None) -> Path:
    src = starling_src.resolve()
    required = (
        "Cargo.toml",
        "crates/sunrise-mod-api/Cargo.toml",
        "crates/sunrise-mod-api/src/lib.rs",
        "crates/sunrise-mod-api/build.rs",
        "crates/sunrise-mod-vocab/Cargo.toml",
        "crates/sunrise-mod-vocab/build.rs",
        "crates/sunrise-mod-vocab/src/exports/text.rs",
    )
    for rel in required:
        if not (src / rel).is_file():
            raise CheckError(f"{src} is not a Starling/Sunrise source tree (missing {rel})")
    if pin is not None:
        stamp = src / STAMP_FILE
        if stamp.is_file():
            recorded = stamp.read_text(encoding="utf-8").splitlines()[0].strip()
            if recorded != pin.commit:
                raise CheckError(f"{src} is stamped {recorded}, expected {pin.commit}")
        elif (src / ".git").exists():
            proc = subprocess.run(
                ["git", "-C", str(src), "rev-parse", "HEAD"], capture_output=True, text=True, check=False
            )
            if proc.returncode == 0 and proc.stdout.strip().lower() != pin.commit:
                raise CheckError(f"{src} is at {proc.stdout.strip()[:12]}, expected pinned {pin.short}")
    return src


def _copy_tree_no_links(src: Path, dst: Path) -> None:
    if src.is_symlink():
        raise CheckError(f"refusing symlink in native mod sources: {src}")
    skip = {"target", ".sunrise", "__pycache__", ".git"}
    for base, dirs, files in os.walk(src, followlinks=False):
        base_path = Path(base)
        kept_dirs = []
        for d in sorted(dirs):
            p = base_path / d
            if p.is_symlink():
                raise CheckError(f"refusing symlinked directory: {p}")
            if d not in skip:
                kept_dirs.append(d)
        dirs[:] = kept_dirs
        rel = base_path.relative_to(src)
        out_base = dst / rel
        out_base.mkdir(parents=True, exist_ok=True)
        for f in sorted(files):
            p = base_path / f
            if p.is_symlink() or not p.is_file():
                raise CheckError(f"refusing non-regular build input: {p}")
            if f.endswith((".pyc", ".pyo", ".part")):
                continue
            shutil.copyfile(p, out_base / f)


def _is_api_dep(name: str, spec: object) -> bool:
    return name == "sunrise-mod-api" or (isinstance(spec, dict) and spec.get("package") == "sunrise-mod-api")


def _rewrite_api_path(manifest_text: str, api_dir: Path) -> str:
    """Rewrite only the canonical SDK sentinel path, then verify every table structurally via tomllib.

    Handles inline tables (`sunrise-mod-api = { path = "..." }`), sub-tables
    (`[dependencies.sunrise-mod-api]`), renamed `package = "sunrise-mod-api"` entries, and
    `target.<cfg>.*` sections while preserving all comments and unrelated lines in the staged copy.
    """
    before = tomllib.loads(manifest_text)
    api_posix = api_dir.resolve().as_posix()
    api_literal = json.dumps(api_posix)  # TOML basic string escaping matches JSON for POSIX paths.
    sentinel_re = re.compile(rf"""(["']){re.escape(CANONICAL_API_PATH)}\1""")

    # The sentinel may never appear in comments or strings unrelated to an API dependency;
    # strip comments outside strings first so a commented example cannot be rewritten silently.
    non_comment = re.sub(r'(?m)#.*$', "", manifest_text)
    found_lines = [m.start() for m in sentinel_re.finditer(non_comment)]
    if not found_lines:
        raise CheckError(f'staged Cargo.toml has no quoted "{CANONICAL_API_PATH}" sentinel')
    rewritten = sentinel_re.sub(api_literal, manifest_text)
    after = tomllib.loads(rewritten)

    before_deps = list(_iter_dep_specs(before, "dependencies"))
    after_deps = list(_iter_dep_specs(after, "dependencies"))
    if [label for label, _, _ in before_deps] != [label for label, _, _ in after_deps]:
        raise CheckError("dependency set changed while rewriting staged Cargo.toml")
    api_count = 0
    for (label, name, old_spec), (_, _, new_spec) in zip(before_deps, after_deps, strict=True):
        if _is_api_dep(name, old_spec):
            if not isinstance(new_spec, dict) or new_spec.get("path") != api_posix:
                raise CheckError(f"{label} was not rewritten to {api_posix}")
            expected = {**old_spec, "path": api_posix}
            if new_spec != expected:
                raise CheckError(f"{label} changed keys other than `path`")
            api_count += 1
        elif new_spec != old_spec:
            raise CheckError(f"unrelated dependency {label} changed during staging")
    if api_count < 1 or len(found_lines) != api_count:
        raise CheckError(
            f"expected {api_count} API path sentinel(s), found {len(found_lines)} quoted occurrence(s)"
        )
    return rewritten


def stage_mod(mod: NativeMod, starling_src: Path, out_dir: Path, pin: Pin | None = None) -> StagedMod:
    src = validate_starling_tree(starling_src, pin)
    api_dir = src / "crates" / "sunrise-mod-api"
    stage_dir = out_dir.resolve() / "staged" / mod.mod_id
    if stage_dir.exists():
        shutil.rmtree(stage_dir)
    stage_dir.mkdir(parents=True)
    source_bytes = (mod.mod_dir / "Cargo.toml").read_bytes()
    cargo = tomllib.loads(source_bytes.decode("utf-8"))

    copied_roots: set[Path] = set()
    for name in ("Cargo.toml", "Cargo.lock", "build.rs", "rust-toolchain.toml"):
        p = mod.mod_dir / name
        if name == "rust-toolchain.toml" and p.exists():
            raise CheckError(f"mods/{mod.mod_id}: per-mod rust-toolchain.toml would override CI's toolchain; omit it")
        if p.is_symlink():
            raise CheckError(f"refusing symlink: {p}")
        if p.is_file() and name != "Cargo.toml":
            shutil.copyfile(p, stage_dir / name)
    if (mod.mod_dir / "src").exists():
        _copy_tree_no_links(mod.mod_dir / "src", stage_dir / "src")
        copied_roots.add(Path("src"))
    for label, name, spec in _iter_dep_specs(cargo, "dependencies"):
        if name == "sunrise-mod-api" or (isinstance(spec, dict) and spec.get("package") == "sunrise-mod-api"):
            continue
        if isinstance(spec, dict) and "path" in spec:
            rel = Path(*PurePosixPath(str(spec["path"])).parts)
            top = Path(rel.parts[0]) if rel.parts else rel
            if top not in copied_roots:
                _copy_tree_no_links(mod.mod_dir / rel, stage_dir / rel)
                copied_roots.add(top)
    if not (stage_dir / "src" / "lib.rs").is_file() and not (
        cargo.get("lib") and (stage_dir / str(cargo["lib"].get("path", ""))).is_file()
    ):
        raise CheckError(f"mods/{mod.mod_id}: staged crate has no library root")

    staged_manifest = _rewrite_api_path(source_bytes.decode("utf-8"), api_dir)
    (stage_dir / "Cargo.toml").write_text(staged_manifest, encoding="utf-8")
    if (mod.mod_dir / "Cargo.toml").read_bytes() != source_bytes:
        raise CheckError(f"mods/{mod.mod_id}/Cargo.toml must never be modified by staging")
    return StagedMod(mod_id=mod.mod_id, source_dir=mod.mod_dir, stage_dir=stage_dir)


def safe_extract_tarball(archive: Path, dest: Path) -> None:
    """Extract a `<repo>-<sha>/...` source tarball without traversal, devices or size bombs.

    GitHub source archives carry regular files/dirs plus occasional in-tree doc symlinks (Starling's
    `CLAUDE.md -> AGENTS.md`). Safe relative file symlinks are materialized as ordinary file copies
    after regular files are written, so no symlink ever lands on disk; absolute links, links escaping
    the root, hardlinks, special files, dangling links and link cycles are refused.
    """
    if dest.exists():
        raise CheckError(f"extraction target already exists: {dest}")
    total = 0
    count = 0
    top_component: str | None = None
    regular_files: set[str] = set()
    pending_links: dict[str, str] = {}
    with tarfile.open(archive, "r:*") as tf:
        for member in tf:
            count += 1
            if count > MAX_MEMBERS:
                raise CheckError(f"tarball has more than {MAX_MEMBERS} entries")
            raw = member.name
            if "\\" in raw or re.match(r"^[A-Za-z]:", raw):
                raise CheckError(f"unsafe tarball path: {raw!r}")
            pure = PurePosixPath(raw)
            if pure.is_absolute() or ".." in pure.parts:
                raise CheckError(f"unsafe tarball path: {raw!r}")
            parts = [p for p in pure.parts if p not in ("", ".")]
            if not parts:
                continue
            if top_component is None:
                top_component = parts[0]
            if parts[0] != top_component or len(parts) < 2:
                if len(parts) == 1 and member.isdir():
                    continue
                raise CheckError(f"tarball entry escapes its top-level folder: {raw!r}")
            rel_posix = "/".join(parts[1:])
            target = dest / Path(*parts[1:])
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True)
                continue
            if member.issym():
                link = member.linkname
                link_pure = PurePosixPath(link)
                if not link or link_pure.is_absolute() or "\\" in link or re.match(r"^[A-Za-z]:", link):
                    raise CheckError(f"unsafe symlink target: {raw!r} -> {link!r}")
                resolved = posixpath.normpath(posixpath.join(posixpath.dirname(rel_posix), link))
                if resolved in ("", ".", "..") or resolved.startswith("../"):
                    raise CheckError(f"symlink escapes source root: {raw!r} -> {link!r}")
                if rel_posix in regular_files:
                    raise CheckError(f"duplicate file/symlink entry: {raw!r}")
                pending_links[rel_posix] = resolved
                continue
            if member.islnk() or not member.isreg():
                raise CheckError(f"tarball hardlink/special entry refused: {raw!r}")
            if rel_posix in pending_links:
                raise CheckError(f"duplicate symlink/file entry: {raw!r}")
            total += member.size
            if member.size > MAX_MEMBER_BYTES or total > MAX_UNPACKED_BYTES:
                raise CheckError("tarball exceeds unpacked size limits")
            target.parent.mkdir(parents=True, exist_ok=True)
            stream = tf.extractfile(member)
            if stream is None:
                raise CheckError(f"unreadable tarball file: {raw!r}")
            remaining = member.size
            with target.open("wb") as out:
                while remaining > 0:
                    chunk = stream.read(min(1 << 20, remaining))
                    if not chunk:
                        raise CheckError(f"truncated tarball member: {raw!r}")
                    out.write(chunk)
                    remaining -= len(chunk)
            target.chmod(0o755 if member.mode & 0o111 else 0o644)
            regular_files.add(rel_posix)
    if top_component is None:
        raise CheckError("empty source tarball")
    for rel_posix in sorted(pending_links):
        seen = {rel_posix}
        cursor = pending_links[rel_posix]
        for _ in range(8):
            if cursor in regular_files:
                break
            if cursor in seen or cursor not in pending_links:
                raise CheckError(f"dangling or cyclic symlink: {rel_posix} -> {cursor}")
            seen.add(cursor)
            cursor = pending_links[cursor]
        else:
            raise CheckError(f"symlink chain too long: {rel_posix}")
        out_path = dest / Path(*PurePosixPath(rel_posix).parts)
        out_path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(dest / Path(*PurePosixPath(cursor).parts), out_path)


def fetch_starling(pin: Pin, cache_dir: Path) -> Path:
    final_dir = cache_dir.resolve() / pin.commit
    if final_dir.is_dir() and (final_dir / STAMP_FILE).is_file():
        return validate_starling_tree(final_dir, pin)
    cache_dir = cache_dir.resolve()
    cache_dir.mkdir(parents=True, exist_ok=True)
    req = Request(pin.tarball_url, headers={"User-Agent": "Mod-starling-native-sdk-check/1"})
    with tempfile.TemporaryDirectory(prefix="starling-fetch-", dir=cache_dir) as tmp:
        tmp_path = Path(tmp)
        archive = tmp_path / "starling.tar.gz"
        written = 0
        with urlopen(req, timeout=DOWNLOAD_TIMEOUT) as resp, archive.open("wb") as out:
            while True:
                chunk = resp.read(1 << 20)
                if not chunk:
                    break
                written += len(chunk)
                if written > MAX_ARCHIVE_BYTES:
                    raise CheckError(f"Starling tarball exceeds {MAX_ARCHIVE_BYTES} bytes")
                out.write(chunk)
        unpack_dir = tmp_path / "unpacked"
        safe_extract_tarball(archive, unpack_dir)
        (unpack_dir / STAMP_FILE).write_text(f"{pin.commit}\n", encoding="utf-8")
        validate_starling_tree(unpack_dir, pin)
        if final_dir.exists():
            shutil.rmtree(final_dir)
        shutil.copytree(unpack_dir, final_dir)
    return final_dir


def normalize_diagnostics(log: str, staged: StagedMod, root: Path, starling_src: Path, pin: Pin) -> str:
    text = log.replace("\r\n", "\n")
    repo_mod = f"{root.resolve().as_posix()}/mods/{staged.mod_id}"
    for prefix in {staged.stage_dir.resolve().as_posix(), str(staged.stage_dir.resolve())}:
        text = text.replace(prefix + "/", repo_mod + "/")
        text = text.replace(prefix + os.sep, repo_mod + os.sep)
    # Cargo invoked with cwd=staged.stage_dir prints relative `--> src/...` / `--> Cargo.toml`.
    rel_loc = re.compile(
        r"(?m)^(\s*-->\s+)((?:src|tests|benches|examples)/[^\s:]+|Cargo\.toml)(:\d+:\d+)"
    )
    text = rel_loc.sub(rf"\g<1>mods/{staged.mod_id}/\2\3", text)
    for sp in {starling_src.resolve().as_posix(), str(starling_src.resolve())}:
        text = text.replace(sp + "/", f"<starling-{pin.short}>/")
    return text


def diagnostic_blocks(log: str) -> list[str]:
    """Split human Cargo/rustc/Clippy output into unique individual diagnostics (not just 4.5 KiB).

    Blank lines inside multi-line `help:` / code-frame blocks are preserved; a new block starts at
    column-0 `error:` / `error[Exxxx]:` / test `---- ... stdout ----` / `thread '...' panicked`.
    `--all-targets` compiles both `lib` and `lib test`, which report the same error at the same
    primary `--> path:line:col` (sometimes spelled `Host` vs `mod_api::Host`); those collapse to one.
    """
    clean = ci_annotate.ANSI_RE.sub("", log)
    starts = [m.start() for m in DIAG_START_RE.finditer(clean)]
    if not starts:
        return []
    starts.append(len(clean))
    blocks: list[str] = []
    seen: set[tuple[str, str, str]] = set()
    for a, b in zip(starts, starts[1:], strict=False):
        block = clean[a:b].rstrip() + "\n"
        first = block.splitlines()[0]
        if DIAG_SKIP_RE.match(first):
            continue
        code_m = DIAG_CODE_RE.match(first)
        loc = ci_annotate.LOCATION_RE.search(block)
        key = (
            code_m.group(1) if code_m else first.split(":", 1)[0],
            loc.group(0).strip() if loc else "",
            re.sub(r"\b\w+::", "", code_m.group(2)) if code_m else first,
        )
        if key in seen:
            continue
        seen.add(key)
        blocks.append(block[:4500])
    return blocks


def emit_annotations(log: str, rc: int, root: Path) -> str:
    """Publish up to MAX_ANNOTATIONS_PER_MOD unique file-linked diagnostics per CI run."""
    if rc == 0:
        return ci_annotate.annotation_for(log, rc, workspace=root)
    blocks = diagnostic_blocks(log)
    if not blocks:
        return ci_annotate.annotation_for(log, rc, workspace=root)
    lines = [
        ci_annotate.annotation_for(block, rc, workspace=root)
        for block in blocks[:MAX_ANNOTATIONS_PER_MOD]
    ]
    if len(blocks) > MAX_ANNOTATIONS_PER_MOD:
        tail: list[str] = []
        for block in blocks[MAX_ANNOTATIONS_PER_MOD : MAX_ANNOTATIONS_PER_MOD + 24]:
            first = block.splitlines()[0]
            loc = ci_annotate.LOCATION_RE.search(block)
            where = loc.group(0).strip() if loc else "(no location)"
            tail.append(f"{where}: {first[:140]}")
        unlisted = len(blocks) - MAX_ANNOTATIONS_PER_MOD - len(tail)
        message = (
            f"{len(blocks)} unique diagnostics total; first {MAX_ANNOTATIONS_PER_MOD} shown in full, "
            "remaining locations:\n"
            + "\n".join(tail)
            + (f"\n... and {unlisted} more (see step log / job summary)" if unlisted else "")
        )
        lines.append("::error::" + ci_annotate.escape_command(message[:3500]))
    return "\n".join(lines)


def _summarize(mod_id: str, log: str, rc: int) -> None:
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if not summary:
        return
    lines = [line for line in log.splitlines() if line.startswith(("test result:", "running ", "    Finished"))]
    if rc == 0:
        body = "\n".join(lines[-12:]) or "check + test + clippy passed"
    else:
        blocks = diagnostic_blocks(log)
        body = ("\n\n".join(blocks) if blocks else log)[-6000:]
    body = ci_annotate.ANSI_RE.sub("", body).replace("```", "` ` `")
    with open(summary, "a", encoding="utf-8") as out:
        out.write(f"\n### `{mod_id}` vs pinned `mod_api` (exit {rc})\n\n```text\n{body}\n```\n")


def run_staged(
    staged: StagedMod,
    *,
    root: Path,
    starling_src: Path,
    target_dir: Path,
    pin: Pin,
    cargo: str = "cargo",
    clippy: bool = True,
) -> tuple[int, str]:
    commands: list[list[str]] = [
        [cargo, "check", "--all-targets", "--color", "never"],
        [cargo, "test", "--all-targets", "--color", "never"],
    ]
    if clippy:
        commands.append([cargo, "clippy", "--all-targets", "--color", "never", "--", *CLIPPY_ARGS])
    env = {
        **os.environ,
        "CARGO_TARGET_DIR": str(target_dir.resolve()),
        "CARGO_TERM_COLOR": "never",
        "RUSTFLAGS": os.environ.get("RUSTFLAGS", ""),
    }
    chunks: list[str] = []
    rc = 0
    check_passed = False
    for cmd in commands:
        # If `check` failed, `test`/`clippy` only repeat type errors. Once `check` passes, run BOTH
        # `test` and `clippy` even when a unit test fails so runtime & lint findings arrive together.
        if rc != 0 and not check_passed:
            break
        header = f"\n== [{staged.mod_id}] $ {' '.join(cmd)}\n"
        proc = subprocess.run(
            cmd, cwd=staged.stage_dir, env=env, capture_output=True, text=True, check=False
        )
        chunks.append(header + proc.stdout + proc.stderr)
        if cmd[1] == "check" and proc.returncode == 0:
            check_passed = True
        if proc.returncode != 0 and rc == 0:
            rc = proc.returncode or 1
    raw = "".join(chunks)
    normalized = normalize_diagnostics(raw, staged, root, starling_src, pin)
    print(normalized, end="" if normalized.endswith("\n") else "\n", flush=True)
    # ci_annotate's CLI exits with rc; call pure formatters so all selected mods still get checked.
    print(emit_annotations(normalized, rc, root), flush=True)
    _summarize(staged.mod_id, normalized, rc)
    return rc, normalized


def _default_scratch(kind: str) -> Path:
    base = os.environ.get("RUNNER_TEMP")
    return Path(base) / f"native-sdk-{kind}" if base else Path(tempfile.gettempdir()) / f"mod-starling-native-{kind}"


def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--repo-root", type=Path, default=ROOT, help="workshop repository root (default: this checkout)")
    sub = p.add_subparsers(dest="command", required=True)

    plan_p = sub.add_parser("plan", help="validate native pins & API paths; optionally validate a local Starling tree")
    plan_p.add_argument("--starling-src", type=Path)
    plan_p.add_argument("--mod", action="append", dest="mods", help="check only this native mod id (repeatable)")

    stage_p = sub.add_parser("stage", help="copy build inputs to OUT and point only staged copies at Starling's mod_api")
    stage_p.add_argument("--starling-src", type=Path, required=True)
    stage_p.add_argument("--out", type=Path, required=True)
    stage_p.add_argument("--mod", action="append", dest="mods")

    run_p = sub.add_parser("run", help="fetch (unless --starling-src), stage, then cargo check + test + clippy")
    run_p.add_argument("--starling-src", type=Path, help="existing Starling source tree instead of downloading")
    run_p.add_argument("--cache", type=Path, default=_default_scratch("cache"))
    run_p.add_argument("--work", type=Path, default=_default_scratch("work"))
    run_p.add_argument("--mod", action="append", dest="mods")
    run_p.add_argument("--cargo", default=os.environ.get("CARGO", "cargo"))
    run_p.add_argument("--no-clippy", action="store_true")
    return p


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    root: Path = args.repo_root.resolve()
    try:
        pin = load_pin(root)
        mods = discover_native_mods(root, pin, getattr(args, "mods", None))
        if args.command == "plan":
            if args.starling_src is not None:
                validate_starling_tree(args.starling_src, pin)
            payload = {
                "commit": pin.commit,
                "game": pin.game,
                "tarball": pin.tarball_url,
                "native_mods": [m.mod_id for m in mods],
            }
            print(json.dumps(payload, indent=2))
            return 0
        if args.command == "stage":
            src = validate_starling_tree(args.starling_src, pin)
            for mod in mods:
                staged = stage_mod(mod, src, args.out, pin)
                print(f"staged {mod.mod_id}: {staged.stage_dir / 'Cargo.toml'}")
            return 0
        if args.command == "run":
            src = (
                validate_starling_tree(args.starling_src, pin)
                if args.starling_src is not None
                else fetch_starling(pin, args.cache)
            )
            work = args.work.resolve()
            target_dir = work / "target"
            target_dir.mkdir(parents=True, exist_ok=True)
            print(
                f"native-sdk-check: {pin.release_name} ({pin.short}, MC {pin.game}) · "
                f"mods: {', '.join(m.mod_id for m in mods)} · shared target: {target_dir}",
                flush=True,
            )
            failed: list[str] = []
            for mod in mods:
                staged = stage_mod(mod, src, work, pin)
                rc, _ = run_staged(
                    staged,
                    root=root,
                    starling_src=src,
                    target_dir=target_dir,
                    pin=pin,
                    cargo=args.cargo,
                    clippy=not args.no_clippy,
                )
                if rc != 0:
                    failed.append(mod.mod_id)
            if failed:
                print(f"native-sdk-check FAILED: {', '.join(failed)}", file=sys.stderr)
                return 1
            print(f"native-sdk-check OK ({len(mods)} native mod(s) against {pin.short})")
            return 0
    except CheckError as exc:
        print(f"::error::native-sdk-check: {ci_annotate.escape_command(str(exc))}", file=sys.stderr)
        return 2
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
