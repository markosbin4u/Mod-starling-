#!/usr/bin/env python3
"""Validate and pack Infinite Villager Trades into a Starling Preview `.smod`.

Follows the package rules of Starling Preview 8 (`preview-2026.12.05`):
  - `sunrise-mod-package`: manifest, zip path rules, icon limits, binary refusal,
    and the packed `api = "0.2"` / `capabilities = ["registries"]` fields that
    `cargo sunrise-mod build` derives.
  - `tools/android_native_sdk.py` (Compile v2): `[native]` pin, root `Cargo.toml`
    with the `.sunrise/sdk/api/crates/sunrise-mod-api` path, `#[mod_api::sunrise_mod]`.
  - Settings check: every translation key used in `src/lib.rs` exists in both
    `en_us.json` and `ar_sa.json`.

Usage:
    python3 build_smod.py [--project infinite_trades] [--out dist/infinite_trades.smod]
"""

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import re
import struct
import sys
import tomllib
import zipfile

MOD_ID_RE = re.compile(r"^[a-z0-9_]{1,64}$")
SEMVER_RE = re.compile(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$")
HEX40_RE = re.compile(r"^[0-9a-f]{40}$")
RESOURCE_PART_RE = re.compile(r"^[a-z0-9_.-]+$")
API_DEP_LINE = 'sunrise-mod-api = { path = ".sunrise/sdk/api/crates/sunrise-mod-api" }'
EXPECTED_LANG_KEYS = {
    "infinite_trades.settings.category",
    *(
        f"infinite_trades.settings.{name}{suffix}"
        for name in ("infinite_uses", "no_demand_markup", "unlock_on_interact", "wandering_trader")
        for suffix in ("", ".tooltip")
    ),
}
# Fixed timestamp keeps builds reproducible (Starling Preview 8 release date).
ZIP_DATE = (2026, 12, 5, 0, 0, 0)


class CheckError(Exception):
    """A validation failure with a human-readable reason."""


def check_zip_path(name: str) -> None:
    if "\\" in name or ":" in name or name.startswith("/"):
        raise CheckError(f"unsafe zip path: {name!r}")
    parts = name.split("/")
    if any(p in ("", ".", "..") or p.endswith((" ", ".")) for p in parts):
        raise CheckError(f"invalid zip path component: {name!r}")


def check_not_binary(name: str, data: bytes) -> None:
    head = data[:1024]
    if head.startswith(b"#!"):
        raise CheckError(f"{name}: script with shebang is refused as executable payload")
    if head.startswith((b"\x7fELF", b"MZ", b"!<arch>\n", b"\x00asm")):
        raise CheckError(f"{name}: prebuilt object code is refused in a source package")
    if head[:4] in (b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\xfe\xed\xfa\xcf", b"\xfe\xed\xfa\xce"):
        raise CheckError(f"{name}: Mach-O binary is refused in a source package")


def check_icon(data: bytes) -> tuple[int, int]:
    if len(data) > 256 * 1024:
        raise CheckError(f"icon.png exceeds 256 KiB ({len(data)} bytes)")
    if data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        raise CheckError("icon.png is not a valid PNG file")
    width, height = struct.unpack(">II", data[16:24])
    if width == 0 or width != height:
        raise CheckError(f"icon.png must be a nonzero square, got {width}x{height}")
    if width > 512:
        raise CheckError(f"icon.png must be at most 512x512, got {width}x{height}")
    return width, height


def completed_manifest(text: str) -> str:
    """Add `api` and `capabilities` to the root table, as `cargo sunrise-mod build` does."""
    root = tomllib.loads(text)
    lines: list[str] = []
    if "api" not in root:
        lines.append('api = "0.2"')
    if "capabilities" not in root:
        lines.append('capabilities = ["registries"]')
    if not lines:
        return text
    addition = "\n".join(lines) + "\n"
    source_lines = text.splitlines(keepends=True)
    for idx, line in enumerate(source_lines):
        if line.lstrip().startswith("["):
            return "".join(source_lines[:idx]) + addition + "\n" + "".join(source_lines[idx:])
    return text.rstrip("\n") + "\n" + addition


def collect_project_files(project: Path) -> dict[str, bytes]:
    selected: dict[str, bytes] = {}
    lowercase: dict[str, str] = {}
    for path in sorted(project.rglob("*")):
        rel = path.relative_to(project)
        parts = rel.parts
        if any(
            part.startswith(".") or part in ("target", "__pycache__")
            for part in parts
        ):
            continue
        if path.is_symlink():
            raise CheckError(f"{rel}: symlinks are refused")
        if path.is_dir():
            continue
        if not path.is_file():
            raise CheckError(f"{rel}: only regular files are allowed")
        mode = path.stat().st_mode
        if mode & 0o111:
            raise CheckError(f"{rel}: executable bit is refused inside a mod package")
        name = PurePosixPath(*parts).as_posix()
        check_zip_path(name)
        lower = name.lower()
        if lower in lowercase:
            raise CheckError(f"{name} and {lowercase[lower]} differ only by case")
        lowercase[lower] = name
        data = path.read_bytes()
        check_not_binary(name, data)
        selected[name] = data
    return selected


def validate(project: Path) -> tuple[dict[str, bytes], dict]:
    manifest_path = project / "sunrise-mod.toml"
    if not manifest_path.is_file():
        raise CheckError(f"missing {manifest_path}")
    manifest_text = manifest_path.read_text(encoding="utf-8")
    manifest = tomllib.loads(manifest_text)

    mod_id = manifest.get("id", "")
    if not MOD_ID_RE.match(mod_id):
        raise CheckError(f"invalid mod id: {mod_id!r}")
    if not isinstance(manifest.get("name"), str) or not manifest["name"].strip():
        raise CheckError("manifest name must be a non-empty string")
    if not SEMVER_RE.match(str(manifest.get("version", ""))):
        raise CheckError(f"version must be full semver (MAJOR.MINOR.PATCH): {manifest.get('version')!r}")
    if manifest.get("side", "client") not in ("client", "server", "both"):
        raise CheckError(f"invalid side: {manifest.get('side')!r}")
    for url_key in ("homepage", "issues", "license_url"):
        if url_key in manifest and not str(manifest[url_key]).startswith(("http://", "https://")):
            raise CheckError(f"{url_key} must be an http(s) URL")

    native = manifest.get("native")
    if not isinstance(native, dict):
        raise CheckError("native mod requires a [native] table")
    if not native.get("game") or not HEX40_RE.match(str(native.get("sunrise", ""))):
        raise CheckError("[native] requires game and an exact 40-hex sunrise commit")
    if "mixins" in native and not HEX40_RE.match(str(native["mixins"])):
        raise CheckError("[native] mixins must be a 40-hex revision")
    for mixin_table in ("mixin", "module", "bridge", "loop"):
        if native.get(mixin_table):
            raise CheckError(f"unexpected [native.{mixin_table}] rows; this mod uses plain Hooks")

    cargo_path = project / "Cargo.toml"
    if not cargo_path.is_file():
        raise CheckError("native mod requires root Cargo.toml")
    cargo_text = cargo_path.read_text(encoding="utf-8")
    tomllib.loads(cargo_text)
    if API_DEP_LINE not in cargo_text:
        raise CheckError(f"Cargo.toml must contain exact line: {API_DEP_LINE}")

    lib_rs = (project / "src" / "lib.rs").read_text(encoding="utf-8")
    if not re.search(r"#\[\s*mod_api\s*::\s*sunrise_mod\s*\]", lib_rs):
        raise CheckError("src/lib.rs must mark its root impl with #[mod_api::sunrise_mod]")
    if "impl Hooks for" not in lib_rs:
        raise CheckError("src/lib.rs must implement mod_api::Hooks")

    files = collect_project_files(project)

    if "icon.png" in files:
        check_icon(files["icon.png"])

    for name, data in files.items():
        if name.startswith(("assets/", "data/")):
            parts = name.split("/")
            if len(parts) < 3 or not all(RESOURCE_PART_RE.match(p) for p in parts):
                raise CheckError(f"{name}: resource paths must be <root>/<namespace>/<path> in [a-z0-9_.-]")
        if name.endswith(".json"):
            try:
                json.loads(data.decode("utf-8"))
            except (ValueError, UnicodeDecodeError) as err:
                raise CheckError(f"{name}: invalid JSON: {err}") from err

    for lang in ("en_us", "ar_sa"):
        lang_name = f"assets/{mod_id}/lang/{lang}.json"
        if lang_name not in files:
            raise CheckError(f"missing translation file: {lang_name}")
        table = json.loads(files[lang_name].decode("utf-8"))
        missing = sorted(EXPECTED_LANG_KEYS - table.keys())
        if missing:
            raise CheckError(f"{lang_name} is missing keys: {', '.join(missing)}")
        for key in EXPECTED_LANG_KEYS:
            if not isinstance(table[key], str) or not table[key].strip():
                raise CheckError(f"{lang_name}: empty translation for {key}")
    if '"infinite_trades.settings.category"' not in lib_rs:
        raise CheckError("category translation key is not referenced in src/lib.rs")
    for pattern in (
        '"infinite_trades.settings.{key}"',
        '"infinite_trades.settings.{key}.tooltip"',
    ):
        if pattern not in lib_rs:
            raise CheckError(f"src/lib.rs must build setting keys with format!({pattern})")

    files["sunrise-mod.toml"] = completed_manifest(manifest_text).encode("utf-8")
    return files, manifest


def write_smod(files: dict[str, bytes], out: Path) -> str:
    out.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for name in sorted(files):
            info = zipfile.ZipInfo(name, date_time=ZIP_DATE)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3  # Unix
            info.external_attr = 0o100644 << 16  # regular non-executable file
            zf.writestr(info, files[name])

    # Read back and verify the finished archive.
    with zipfile.ZipFile(out, "r") as zf:
        names = zf.namelist()
        if len(names) != len(set(names)):
            raise CheckError("duplicate zip entries")
        for info in zf.infolist():
            check_zip_path(info.filename)
            if (info.external_attr >> 16) & 0o111:
                raise CheckError(f"{info.filename}: executable attribute in archive")
        packed_manifest = tomllib.loads(zf.read("sunrise-mod.toml").decode("utf-8"))
        if packed_manifest.get("api") != "0.2" or packed_manifest.get("capabilities") != ["registries"]:
            raise CheckError("packed manifest lost derived api/capabilities")
    return hashlib.sha256(out.read_bytes()).hexdigest()


def main() -> int:
    root = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--project", type=Path, default=root / "infinite_trades")
    parser.add_argument("--out", type=Path, default=root / "dist" / "infinite_trades.smod")
    args = parser.parse_args()

    try:
        files, manifest = validate(args.project.resolve())
        out = args.out.resolve()
        digest = write_smod(files, out)
    except (CheckError, OSError, tomllib.TOMLDecodeError) as err:
        print(f"error: {err}", file=sys.stderr)
        return 1

    native = manifest["native"]
    print("check: OK")
    print(f"  mod:      {manifest['name']} ({manifest['id']} v{manifest['version']})")
    print(f"  side:     {manifest.get('side', 'client')}")
    print(f"  pin:      game {native['game']}, commit {native['sunrise']}")
    print(f"  files:    {len(files)} entries, translations en_us + ar_sa verified")
    print(f"  package:  {out} ({out.stat().st_size:,} bytes)")
    print(f"  sha256:   {digest}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
