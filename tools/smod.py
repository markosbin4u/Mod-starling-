#!/usr/bin/env python3
"""Starling mod workshop — stdlib-only CLI (Python 3.11+).

One tool for every mod in `mods/<id>/`:
    python3 tools/smod.py list
    python3 tools/smod.py new my_mod --name "My Mod" --type native --summary "..."
    python3 tools/smod.py icon [MOD ...] [--all]
    python3 tools/smod.py check [MOD ...] [--all] [--strict-pin]
    python3 tools/smod.py build [MOD ...] [--all] [--out-dir dist]
    python3 tools/smod.py pin [--commit SHA --game VER --tag TAG --release-name NAME]
    python3 tools/smod.py catalog [--check]

Package rules follow the pinned Starling target in `starling.json`:
`sunrise-mod-package` (manifest, zip paths, icon limits, binary refusal, derived
`api = "0.2"` / `capabilities = ["registries"]`) and `tools/android_native_sdk.py`
(Compile v2 staging for `[native]` packages without mixin tables).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import struct
import sys
import tomllib
import zipfile
import zlib

ROOT = Path(os.environ.get("SMOD_REPO_ROOT", Path(__file__).resolve().parent.parent)).resolve()
CONFIG_PATH = ROOT / "starling.json"
MODS_DIRNAME = "mods"

MOD_ID_RE = re.compile(r"^[a-z0-9_]{1,64}$")
ANDROID_CRATE_ID_RE = re.compile(r"^[a-z0-9][a-z0-9_]{0,63}$")
SEMVER_RE = re.compile(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$")
HEX40_RE = re.compile(r"^[0-9a-f]{40}$")
RESOURCE_PART_RE = re.compile(r"^[a-z0-9_.-]+$")
API_DEP_LINE = 'sunrise-mod-api = { path = ".sunrise/sdk/api/crates/sunrise-mod-api" }'
RESERVED_NAMESPACES = {"minecraft", "c", "sunrise"}
ZIP_DATE = (2026, 12, 5, 0, 0, 0)

# Allowlist of root entries shipped inside a `.smod` (mod.json, .gitignore, etc. stay repo-only).
PACKABLE_ROOT_FILES = {
    "sunrise-mod.toml",
    "icon.png",
    "Cargo.toml",
    "Cargo.lock",
    "uses.json",
}

CATALOG_START = "<!-- MODS:START -->"
CATALOG_END = "<!-- MODS:END -->"

THEMES: dict[str, dict[str, tuple[int, int, int, int]]] = {
    "emerald": {"hi": (150, 255, 190, 255), "mid": (50, 220, 115, 255), "low": (18, 145, 66, 255)},
    "ruby": {"hi": (255, 170, 180, 255), "mid": (235, 70, 92, 255), "low": (155, 28, 48, 255)},
    "sapphire": {"hi": (160, 215, 255, 255), "mid": (66, 150, 240, 255), "low": (26, 84, 165, 255)},
    "amethyst": {"hi": (225, 185, 255, 255), "mid": (166, 98, 235, 255), "low": (102, 50, 165, 255)},
    "gold": {"hi": (255, 240, 160, 255), "mid": (245, 196, 64, 255), "low": (175, 122, 22, 255)},
    "copper": {"hi": (255, 205, 175, 255), "mid": (228, 128, 86, 255), "low": (150, 74, 44, 255)},
}

# Compact 5x7 uppercase/digit bitmap font for stdlib monogram icons.
FONT_5X7: dict[str, tuple[str, ...]] = {
    "A": ("01110", "10001", "10001", "11111", "10001", "10001", "10001"),
    "B": ("11110", "10001", "10001", "11110", "10001", "10001", "11110"),
    "C": ("01111", "10000", "10000", "10000", "10000", "10000", "01111"),
    "D": ("11110", "10001", "10001", "10001", "10001", "10001", "11110"),
    "E": ("11111", "10000", "10000", "11110", "10000", "10000", "11111"),
    "F": ("11111", "10000", "10000", "11110", "10000", "10000", "10000"),
    "G": ("01111", "10000", "10000", "10111", "10001", "10001", "01111"),
    "H": ("10001", "10001", "10001", "11111", "10001", "10001", "10001"),
    "I": ("11111", "00100", "00100", "00100", "00100", "00100", "11111"),
    "J": ("00111", "00010", "00010", "00010", "10010", "10010", "01100"),
    "K": ("10001", "10010", "10100", "11000", "10100", "10010", "10001"),
    "L": ("10000", "10000", "10000", "10000", "10000", "10000", "11111"),
    "M": ("10001", "11011", "10101", "10101", "10001", "10001", "10001"),
    "N": ("10001", "11001", "10101", "10011", "10001", "10001", "10001"),
    "O": ("01110", "10001", "10001", "10001", "10001", "10001", "01110"),
    "P": ("11110", "10001", "10001", "11110", "10000", "10000", "10000"),
    "Q": ("01110", "10001", "10001", "10001", "10101", "10010", "01101"),
    "R": ("11110", "10001", "10001", "11110", "10100", "10010", "10001"),
    "S": ("01111", "10000", "10000", "01110", "00001", "00001", "11110"),
    "T": ("11111", "00100", "00100", "00100", "00100", "00100", "00100"),
    "U": ("10001", "10001", "10001", "10001", "10001", "10001", "01110"),
    "V": ("10001", "10001", "10001", "10001", "10001", "01010", "00100"),
    "W": ("10001", "10001", "10001", "10101", "10101", "11011", "10001"),
    "X": ("10001", "10001", "01010", "00100", "01010", "10001", "10001"),
    "Y": ("10001", "10001", "01010", "00100", "00100", "00100", "00100"),
    "Z": ("11111", "00001", "00010", "00100", "01000", "10000", "11111"),
    "0": ("01110", "10011", "10101", "10101", "11001", "10001", "01110"),
    "1": ("00100", "01100", "00100", "00100", "00100", "00100", "01110"),
    "2": ("01110", "10001", "00001", "00010", "00100", "01000", "11111"),
    "3": ("11110", "00001", "00001", "01110", "00001", "00001", "11110"),
    "4": ("00010", "00110", "01010", "10010", "11111", "00010", "00010"),
    "5": ("11111", "10000", "11110", "00001", "00001", "10001", "01110"),
    "6": ("01110", "10000", "10000", "11110", "10001", "10001", "01110"),
    "7": ("11111", "00001", "00010", "00100", "01000", "01000", "01000"),
    "8": ("01110", "10001", "10001", "01110", "10001", "10001", "01110"),
    "9": ("01110", "10001", "10001", "01111", "00001", "00001", "01110"),
}


class CheckError(Exception):
    """A validation or packaging failure with a clear reason."""


# ---------------------------------------------------------------------------
# Config & discovery
# ---------------------------------------------------------------------------


def load_config(root: Path = ROOT) -> dict:
    if not (root / CONFIG_PATH.name).is_file():
        return {
            "repository": "markosbin4u/Mod-starling-",
            "download_branch": "main",
            "default_authors": [],
            "license": "MIT",
            "target": {"game": "26.3", "commit": "", "release_name": "Starling"},
        }
    return json.loads((root / CONFIG_PATH.name).read_text(encoding="utf-8"))


def discover_mods(root: Path = ROOT) -> list[Path]:
    mods_dir = root / MODS_DIRNAME
    if not mods_dir.is_dir():
        return []
    return sorted(
        p for p in mods_dir.iterdir() if p.is_dir() and (p / "sunrise-mod.toml").is_file()
    )


def select_mods(names: list[str], all_mods: bool, root: Path = ROOT) -> list[Path]:
    available = {p.name: p for p in discover_mods(root)}
    if all_mods or (not names and len(available) == 1):
        chosen = list(available.values())
    elif not names:
        raise CheckError("specify at least one mod id or pass --all")
    else:
        chosen = []
        for name in names:
            path = available.get(name)
            if path is None and (root / name / "sunrise-mod.toml").is_file():
                path = root / name
            if path is None:
                raise CheckError(f"unknown mod {name!r}; available: {', '.join(available) or '(none)'}")
            chosen.append(path)
    if not chosen:
        raise CheckError(f"no mods found under {MODS_DIRNAME}/")
    return chosen


def load_mod_meta(project: Path, manifest: dict) -> dict:
    meta_path = project / "mod.json"
    meta = json.loads(meta_path.read_text(encoding="utf-8")) if meta_path.is_file() else {}
    meta.setdefault("summary_en", manifest.get("description", ""))
    meta.setdefault("summary_ar", meta["summary_en"])
    meta.setdefault("features", list(meta.get("features_en") or []))
    meta.setdefault("tags", [])
    meta.setdefault("status", "experimental")
    meta.setdefault("tested_on", "")
    meta.setdefault("require_bilingual", True)
    return meta


# ---------------------------------------------------------------------------
# PNG & icon generation (stdlib)
# ---------------------------------------------------------------------------


def png_chunk(kind: bytes, payload: bytes) -> bytes:
    return (
        struct.pack(">I", len(payload))
        + kind
        + payload
        + struct.pack(">I", zlib.crc32(kind + payload) & 0xFFFFFFFF)
    )


def encode_rgba_png(width: int, height: int, pixels: list[tuple[int, int, int, int]]) -> bytes:
    if len(pixels) != width * height:
        raise ValueError("pixel buffer size mismatch")
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        for x in range(width):
            raw.extend(pixels[y * width + x])
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", ihdr)
        + png_chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + png_chunk(b"IEND", b"")
    )


def render_sprite_icon(spec: dict) -> bytes:
    rows = spec["rows"]
    palette = {k: tuple(v) for k, v in spec["palette"].items()}
    scale = int(spec.get("scale", 8))
    side = len(rows)
    if side == 0 or any(len(r) != side for r in rows):
        raise CheckError("sprite icon rows must form a non-empty square")
    base = [[palette[ch] for ch in row] for row in rows]
    size = side * scale
    pixels = [base[y // scale][x // scale] for y in range(size) for x in range(size)]
    return encode_rgba_png(size, size, pixels)


def render_monogram_icon(spec: dict, mod_id: str) -> bytes:
    theme = THEMES.get(spec.get("theme", "emerald"), THEMES["emerald"])
    letters = (spec.get("text") or "".join(w[0] for w in mod_id.split("_") if w)[:2]).upper()[:2]
    scale = int(spec.get("scale", 4))  # 32 * 4 = 128
    side = 32
    transparent = (0, 0, 0, 0)
    border = (18, 28, 23, 255)
    bg_top = (36, 54, 44, 255)
    bg_bot = (25, 39, 31, 255)
    grid = [[transparent for _ in range(side)] for _ in range(side)]

    def inside_round(x: int, y: int) -> bool:
        r = 5
        cx = min(max(x, r), side - 1 - r)
        cy = min(max(y, r), side - 1 - r)
        return (x - cx) ** 2 + (y - cy) ** 2 <= r * r + 3

    for y in range(side):
        for x in range(side):
            if not inside_round(x, y):
                continue
            edge = (
                x == 0 or y == 0 or x == side - 1 or y == side - 1
                or not all(
                    inside_round(nx, ny)
                    for nx, ny in ((x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1))
                    if 0 <= nx < side and 0 <= ny < side
                )
            )
            if edge:
                grid[y][x] = border
            else:
                t = y / (side - 1)
                grid[y][x] = tuple(
                    int(bg_top[i] + (bg_bot[i] - bg_top[i]) * t) for i in range(3)
                ) + (255,)

    # Small gem pips in the top corners.
    for x in (4, side - 5):
        grid[4][x] = theme["mid"]
        grid[3][x] = theme["hi"]
        grid[4][x - 1 if x < side // 2 else x + 1] = theme["low"]

    px_scale = 2 if len(letters) <= 2 else 1
    glyphs = [FONT_5X7.get(c, FONT_5X7["X"]) for c in letters]
    width_px = (len(glyphs) * 5 + max(0, len(glyphs) - 1) * 2) * px_scale
    height_px = 7 * px_scale
    ox = (side - width_px) // 2
    oy = (side - height_px) // 2 + 1
    for gi, glyph in enumerate(glyphs):
        gx = ox + gi * 7 * px_scale
        for ry, line in enumerate(glyph):
            for rx, bit in enumerate(line):
                if bit != "1":
                    continue
                for dy in range(px_scale):
                    for dx in range(px_scale):
                        x = gx + rx * px_scale + dx
                        y = oy + ry * px_scale + dy
                        if 0 <= x < side and 0 <= y + 1 < side:
                            grid[y + 1][x] = theme["low"]
                            grid[y][x] = theme["hi"] if dy == 0 else theme["mid"]

    size = side * scale
    pixels = [grid[y // scale][x // scale] for y in range(size) for x in range(size)]
    return encode_rgba_png(size, size, pixels)


def generate_icon(project: Path, manifest: dict, meta: dict, write: bool = True) -> bytes:
    spec = dict(meta.get("icon") or {})
    kind = spec.get("kind", "monogram")
    data = (
        render_sprite_icon(spec)
        if kind == "sprite"
        else render_monogram_icon(spec, manifest["id"])
    )
    check_icon(data)
    if write:
        (project / "icon.png").write_bytes(data)
    return data


# ---------------------------------------------------------------------------
# Validation
# ---------------------------------------------------------------------------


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
    root = tomllib.loads(text)
    if root.get("api", "0.2") != "0.2":
        raise CheckError(f"unsupported api {root['api']!r}; Sunrise reads \"0.2\"")
    if "capabilities" in root and root["capabilities"] != ["registries"]:
        raise CheckError('capabilities must be ["registries"] (or omitted so the packer adds it)')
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


def is_packable(rel: tuple[str, ...]) -> bool:
    if any(part.startswith(".") or part in ("target", "__pycache__") for part in rel):
        return False
    if len(rel) == 1:
        name = rel[0]
        return (
            name in PACKABLE_ROOT_FILES
            or name.startswith(("README", "LICENSE", "LICENCE", "COPYING", "NOTICE"))
        )
    return rel[0] in ("src", "assets", "data", "runtime")


def collect_project_files(project: Path) -> dict[str, bytes]:
    selected: dict[str, bytes] = {}
    lowercase: dict[str, str] = {}
    for path in sorted(project.rglob("*")):
        rel = path.relative_to(project).parts
        if not is_packable(rel):
            continue
        if path.is_symlink():
            raise CheckError(f"{'/'.join(rel)}: symlinks are refused")
        if path.is_dir():
            continue
        if not path.is_file():
            raise CheckError(f"{'/'.join(rel)}: only regular files are allowed")
        if path.stat().st_mode & 0o111:
            raise CheckError(f"{'/'.join(rel)}: executable bit is refused inside a mod package")
        name = PurePosixPath(*rel).as_posix()
        check_zip_path(name)
        lower = name.lower()
        if lower in lowercase:
            raise CheckError(f"{name} and {lowercase[lower]} differ only by case")
        lowercase[lower] = name
        data = path.read_bytes()
        check_not_binary(name, data)
        selected[name] = data
    return selected


def own_id(namespace: str, value: object, owned: set[str]) -> str | None:
    if not isinstance(value, str) or value.startswith("#"):
        return None
    ns, sep, path = value.partition(":")
    if sep and ns in owned:
        return value
    if not sep and namespace in owned:
        return f"{namespace}:{value}"
    return None


def check_content_references(files: dict[str, bytes], owned: set[str]) -> list[str]:
    """Offline cross-file checks for blocks, items, models, recipes, loot and tags."""
    warnings: list[str] = []
    blocks: set[str] = set()
    items: set[str] = set()
    parsed: dict[str, object] = {}

    for name, data in files.items():
        if name.endswith(".json") and name.startswith(("assets/", "data/")):
            try:
                parsed[name] = json.loads(data.decode("utf-8"))
            except (ValueError, UnicodeDecodeError) as err:
                raise CheckError(f"{name}: invalid JSON: {err}") from err

    for name in parsed:
        parts = name.split("/")
        if len(parts) >= 5 and parts[0] == "data" and parts[1] in owned and parts[2] == "sunrise":
            ident = f"{parts[1]}:{'/'.join(parts[4:])[:-5]}"
            if parts[3] == "block":
                blocks.add(ident)
                decl = parsed[name]
                if not isinstance(decl, dict) or not isinstance(decl.get("template"), str):
                    raise CheckError(f"{name}: block declaration needs a string \"template\"")
                if isinstance(decl, dict) and decl.get("item", True):
                    items.add(ident)
            elif parts[3] == "item":
                items.add(ident)

    def has_model(ref: str) -> bool:
        ns, _, path = ref.partition(":")
        return f"assets/{ns}/models/{path}.json" in files

    def has_texture(ref: str) -> bool:
        ns, _, path = ref.partition(":")
        return f"assets/{ns}/textures/{path}.png" in files

    def has_lang(ident: str, kind: str, lang: str) -> bool:
        ns, _, path = ident.partition(":")
        table = parsed.get(f"assets/{ns}/lang/{lang}.json")
        return isinstance(table, dict) and f"{kind}.{ns}.{path.replace('/', '.')}" in table

    def check_ref(ref: object, ns: str, exists: bool, where: str) -> None:
        found = own_id(ns, ref, owned)
        if found and not exists:
            raise CheckError(f"{where}: unresolved own reference {found!r}")

    for name, doc in parsed.items():
        parts = name.split("/")
        ns = parts[1]
        if ns not in owned:
            continue
        if parts[0] == "assets" and len(parts) >= 4:
            if parts[2] == "blockstates" and isinstance(doc, dict):
                variants = doc.get("variants", {})
                if isinstance(variants, dict):
                    for state, val in variants.items():
                        entries = val if isinstance(val, list) else [val]
                        for entry in entries:
                            if isinstance(entry, dict) and "model" in entry:
                                ref = own_id(ns, entry["model"], owned)
                                if ref:
                                    check_ref(ref, ns, has_model(ref), f"{name} variants[{state!r}]")
            elif parts[2] == "models" and isinstance(doc, dict):
                parent = own_id(ns, doc.get("parent"), owned)
                if parent and parent != f"{ns}:builtin/generated":
                    check_ref(parent, ns, has_model(parent), f"{name} parent")
                textures = doc.get("textures", {})
                if isinstance(textures, dict):
                    for slot, tex in textures.items():
                        ref = own_id(ns, tex, owned)
                        if ref:
                            check_ref(ref, ns, has_texture(ref), f"{name} textures.{slot}")
            elif parts[2] == "items" and isinstance(doc, dict):
                model = doc.get("model")
                if isinstance(model, dict):
                    ref = own_id(ns, model.get("model"), owned)
                    if ref:
                        check_ref(ref, ns, has_model(ref), f"{name} model.model")
        elif parts[0] == "data" and len(parts) >= 4:
            kind = parts[2]
            if kind == "recipe" and isinstance(doc, dict):
                result = doc.get("result")
                result_id = result.get("id") if isinstance(result, dict) else result
                check_ref(result_id, ns, result_id in items, f"{name} result")
                rtype = str(doc.get("type", ""))
                if rtype.endswith("crafting_shapeless"):
                    for idx, ing in enumerate(doc.get("ingredients", [])):
                        if isinstance(ing, str):
                            check_ref(ing, ns, ing in items, f"{name} ingredients[{idx}]")
                elif rtype.endswith("crafting_shaped"):
                    key = doc.get("key", {})
                    if isinstance(key, dict):
                        for sym, ing in key.items():
                            if isinstance(ing, str):
                                check_ref(ing, ns, ing in items, f"{name} key.{sym}")
            elif kind == "loot_table":
                def walk(node: object) -> None:
                    if isinstance(node, dict):
                        if str(node.get("type", "")).endswith(":item") and "name" in node:
                            check_ref(node["name"], ns, node["name"] in items, f"{name} loot entry")
                        for v in node.values():
                            walk(v)
                    elif isinstance(node, list):
                        for v in node:
                            walk(v)
                walk(doc)

    for name, doc in parsed.items():
        parts = name.split("/")
        if len(parts) >= 5 and parts[0] == "data" and parts[2] == "tags" and isinstance(doc, dict):
            registry = parts[3]
            known = blocks if registry == "block" else items if registry == "item" else set()
            for idx, val in enumerate(doc.get("values", [])):
                if isinstance(val, str) and not val.startswith("#") and known:
                    check_ref(val, parts[1], val in known, f"{name} values[{idx}]")

    for ident in sorted(blocks):
        if not has_lang(ident, "block", "en_us"):
            warnings.append(f"missing en_us name for {ident}")
        if not has_lang(ident, "block", "ar_sa"):
            warnings.append(f"missing ar_sa name for {ident}")
    for ident in sorted(items - blocks):
        if not has_lang(ident, "item", "en_us"):
            warnings.append(f"missing en_us name for {ident}")
        if not has_lang(ident, "item", "ar_sa"):
            warnings.append(f"missing ar_sa name for {ident}")
    return warnings


def check_bilingual_lang(files: dict[str, bytes], mod_id: str, owned: set[str], required: bool) -> list[str]:
    warnings: list[str] = []
    tables: dict[str, dict] = {}
    for lang in ("en_us", "ar_sa"):
        path = f"assets/{mod_id}/lang/{lang}.json"
        raw = files.get(path)
        if raw is None:
            msg = f"missing translation file: {path}"
            if required:
                raise CheckError(msg)
            warnings.append(msg)
            continue
        table = json.loads(raw.decode("utf-8"))
        if not isinstance(table, dict):
            raise CheckError(f"{path}: language file must be a JSON object")
        for key, value in table.items():
            if not isinstance(value, str) or not value.strip():
                raise CheckError(f"{path}: empty translation for {key}")
        tables[lang] = table

    if required and len(tables) == 2:
        en, ar = tables["en_us"], tables["ar_sa"]
        missing_ar = sorted(set(en) - set(ar))
        missing_en = sorted(set(ar) - set(en))
        if missing_ar:
            raise CheckError(f"ar_sa.json is missing keys: {', '.join(missing_ar)}")
        if missing_en:
            raise CheckError(f"en_us.json is missing keys: {', '.join(missing_en)}")
    return warnings


def validate(
    project: Path,
    config: dict | None = None,
    strict_pin: bool = False,
) -> tuple[dict[str, bytes], dict, dict, list[str]]:
    config = config or load_config(project.resolve().parents[1] if project.resolve().parent.name == MODS_DIRNAME else ROOT)
    warnings: list[str] = []
    manifest_path = project / "sunrise-mod.toml"
    if not manifest_path.is_file():
        raise CheckError(f"missing {manifest_path}")
    manifest_text = manifest_path.read_text(encoding="utf-8")
    manifest = tomllib.loads(manifest_text)

    mod_id = manifest.get("id", "")
    if not isinstance(mod_id, str) or not MOD_ID_RE.match(mod_id):
        raise CheckError(f"invalid mod id: {mod_id!r}")
    if project.name != mod_id:
        raise CheckError(f"folder name {project.name!r} must match mod id {mod_id!r}")
    if not isinstance(manifest.get("name"), str) or not manifest["name"].strip():
        raise CheckError("manifest name must be a non-empty string")
    if not SEMVER_RE.match(str(manifest.get("version", ""))):
        raise CheckError(f"version must be full semver (MAJOR.MINOR.PATCH): {manifest.get('version')!r}")
    side = manifest.get("side", "client")
    if side not in ("client", "server", "both"):
        raise CheckError(f"invalid side: {side!r}")
    for url_key in ("homepage", "issues", "license_url"):
        if url_key in manifest:
            url = str(manifest[url_key])
            if not url.startswith(("http://", "https://")) or len(url) > 2048:
                raise CheckError(f"{url_key} must be an http(s) URL of at most 2048 chars")

    extra_ns = manifest.get("namespaces", [])
    if not isinstance(extra_ns, list) or any(
        not isinstance(ns, str) or not MOD_ID_RE.match(ns) or ns in RESERVED_NAMESPACES or ns == mod_id
        for ns in extra_ns
    ):
        raise CheckError(f"invalid extra namespaces: {extra_ns!r}")
    owned = {mod_id, *extra_ns}

    native = manifest.get("native")
    is_native = native is not None
    cargo_path = project / "Cargo.toml"
    if is_native:
        if not isinstance(native, dict):
            raise CheckError("[native] must be a TOML table")
        if not ANDROID_CRATE_ID_RE.match(mod_id):
            raise CheckError(f"{mod_id!r} is not a valid Android native crate name")
        if not native.get("game") or not HEX40_RE.match(str(native.get("sunrise", ""))):
            raise CheckError("[native] requires game and an exact 40-hex sunrise commit")
        if "mixins" in native and not HEX40_RE.match(str(native["mixins"])):
            raise CheckError("[native] mixins must be a 40-hex revision")
        for mixin_table in ("mixin", "module", "bridge", "loop"):
            if native.get(mixin_table):
                warnings.append(f"[native.{mixin_table}] uses Starling's grouped mixin build path")
        target = config.get("mod_targets", {}).get(mod_id, config.get("target", {}))
        if target.get("commit") and native["sunrise"] != target["commit"]:
            msg = f"pin {native['sunrise'][:10]} differs from starling.json target {target['commit'][:10]}"
            if strict_pin:
                raise CheckError(msg + " (run `python3 tools/smod.py pin` or update starling.json)")
            warnings.append(msg)
        if not cargo_path.is_file():
            raise CheckError("native mod requires root Cargo.toml")
        cargo_text = cargo_path.read_text(encoding="utf-8")
        tomllib.loads(cargo_text)
        if API_DEP_LINE not in cargo_text:
            raise CheckError(f"Cargo.toml must contain exact line: {API_DEP_LINE}")
        lib_path = project / "src" / "lib.rs"
        if not lib_path.is_file():
            raise CheckError("native mod requires src/lib.rs")
        lib_rs = lib_path.read_text(encoding="utf-8")
        if not re.search(r"#\[\s*mod_api\s*::\s*sunrise_mod\s*\]", lib_rs):
            raise CheckError("src/lib.rs must mark its root impl with #[mod_api::sunrise_mod]")
        if "impl Hooks for" not in lib_rs:
            raise CheckError("src/lib.rs must implement mod_api::Hooks")
    elif cargo_path.is_file() or (project / "src").is_dir():
        raise CheckError("Cargo.toml / src/ without [native] is an inconsistent code declaration")

    files = collect_project_files(project)
    if "icon.png" not in files:
        warnings.append("no icon.png (run `python3 tools/smod.py icon " + mod_id + "`)")
    else:
        check_icon(files["icon.png"])

    for name in files:
        if name.startswith(("assets/", "data/")):
            parts = name.split("/")
            if len(parts) < 3 or not all(RESOURCE_PART_RE.match(p) for p in parts):
                raise CheckError(f"{name}: resource paths must be <root>/<namespace>/<path> in [a-z0-9_.-]")

    warnings.extend(check_content_references(files, owned))
    meta = load_mod_meta(project, manifest)
    warnings.extend(check_bilingual_lang(files, mod_id, owned, bool(meta.get("require_bilingual", True))))

    # Literal SettingSpec labels/tooltips must exist in en_us when translations are shipped.
    en_path = f"assets/{mod_id}/lang/en_us.json"
    if is_native and en_path in files:
        en_table = json.loads(files[en_path].decode("utf-8"))
        lib_rs = (project / "src" / "lib.rs").read_text(encoding="utf-8")
        literal_keys = re.findall(r'SettingSpec::\w+\(\s*"[^"]+"\s*,\s*"([a-z0-9_.-]+)"', lib_rs)
        literal_keys += re.findall(r'\.tooltip\(\s*"([a-z0-9_.-]+)"\s*\)', lib_rs)
        for key in literal_keys:
            if key.startswith(f"{mod_id}.") and key not in en_table:
                raise CheckError(f"src/lib.rs references setting translation {key!r} missing from {en_path}")

    if manifest.get("runtime"):
        runtime = manifest["runtime"]
        if not isinstance(runtime, dict):
            raise CheckError("[runtime] must map package paths to SHA-512 hex digests")
        for rel, digest in runtime.items():
            if rel not in files or not str(rel).startswith("runtime/"):
                raise CheckError(f"[runtime] lists missing file {rel!r}")
            if hashlib.sha512(files[rel]).hexdigest() != digest:
                raise CheckError(f"[runtime] SHA-512 mismatch for {rel}")

    files["sunrise-mod.toml"] = completed_manifest(manifest_text).encode("utf-8")
    return files, manifest, meta, warnings


# ---------------------------------------------------------------------------
# Packing
# ---------------------------------------------------------------------------


def pack_bytes(files: dict[str, bytes]) -> bytes:
    import io

    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for name in sorted(files):
            info = zipfile.ZipInfo(name, date_time=ZIP_DATE)
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            zf.writestr(info, files[name])
    return buf.getvalue()


def verify_archive(data: bytes) -> None:
    import io

    with zipfile.ZipFile(io.BytesIO(data), "r") as zf:
        names = zf.namelist()
        if len(names) != len(set(names)):
            raise CheckError("duplicate zip entries")
        for info in zf.infolist():
            check_zip_path(info.filename)
            if (info.external_attr >> 16) & 0o111:
                raise CheckError(f"{info.filename}: executable attribute in archive")
        packed = tomllib.loads(zf.read("sunrise-mod.toml").decode("utf-8"))
        if packed.get("api") != "0.2" or packed.get("capabilities") != ["registries"]:
            raise CheckError("packed manifest lost derived api/capabilities")


def build_mod(project: Path, out_dir: Path, config: dict, strict_pin: bool = False) -> dict:
    files, manifest, meta, warnings = validate(project, config=config, strict_pin=strict_pin)
    data = pack_bytes(files)
    verify_archive(data)
    out_dir.mkdir(parents=True, exist_ok=True)
    out = out_dir / f"{manifest['id']}.smod"
    out.write_bytes(data)
    return {
        "id": manifest["id"],
        "name": manifest["name"],
        "version": str(manifest["version"]),
        "kind": "native" if "native" in manifest else "content",
        "side": manifest.get("side", "client"),
        "path": out,
        "size": len(data),
        "entries": len(files),
        "sha256": hashlib.sha256(data).hexdigest(),
        "summary_ar": meta.get("summary_ar", ""),
        "summary_en": meta.get("summary_en", ""),
        "tags": meta.get("tags", []),
        "status": meta.get("status", "experimental"),
        "tested_on": meta.get("tested_on", ""),
        "warnings": warnings,
    }


# ---------------------------------------------------------------------------
# Scaffolding (`new`)
# ---------------------------------------------------------------------------


def default_mod_json(mod_id: str, kind: str, summary_ar: str, summary_en: str, theme: str, config: dict) -> dict:
    initials = "".join(part[0] for part in mod_id.split("_") if part)[:2].upper() or mod_id[:2].upper()
    summary = summary_en or summary_ar
    meta: dict = {
        "summary_en": summary or f"{kind.capitalize()} mod for Starling.",
        "features_en": [
            "Describe the first player-facing feature here.",
            "Describe the second player-facing feature here.",
            "Live settings localized in English (en_us) and Arabic (ar_sa).",
        ],
        "tags": ["gameplay" if kind == "native" else "content"],
        "status": "experimental",
        "tested_on": "",
        "require_bilingual": True,
        "icon": {"kind": "monogram", "text": initials, "theme": theme},
    }
    if summary_ar and summary_ar != summary_en:
        meta["summary_ar"] = summary_ar
    return meta


def scaffold_native(mod_id: str, name: str, authors: list[str], config: dict, description: str = "") -> dict[str, str]:
    target = config["target"]
    repo = config["repository"]
    license_id = config.get("license", "MIT")
    manifest = f'''id = "{mod_id}"
name = {json.dumps(name, ensure_ascii=False)}
version = "0.1.0"
description = {json.dumps(description, ensure_ascii=False)}
authors = {json.dumps(authors, ensure_ascii=False)}
license = "{license_id}"
homepage = "https://github.com/{repo}"
issues = "https://github.com/{repo}/issues"
side = "both"

# Pinned to {target.get("release_name", "Starling")} ({target.get("release_tag", "")}).
# Starling's Compile builds this against the exact Starling APK on the phone.
[native]
game = "{target["game"]}"
sunrise = "{target["commit"]}"
'''
    cargo = f'''[package]
name = "mod-{mod_id}"
version = "0.1.0"
edition = "2024"

[dependencies]
# Fetched into .sunrise/sdk/ by `cargo sunrise-mod`; Compile v2 swaps in the game's own API crate.
{API_DEP_LINE}
'''
    lib_rs = f'''//! {name} — Starling (Sunrise) native mod.
//!
//! Implement only the `Hooks` methods you need inside the single marked
//! `impl Hooks` block below. Keep per-tick / per-frame work minimal on phones.

// `deny` (not `forbid`): Starling's prebuilt entry appends `#[unsafe(no_mangle)]` exports
// with a module-local override, which `forbid` would reject before compiling.
#![deny(unsafe_code)]

use std::sync::OnceLock;

use mod_api::{{
    self, Hooks, Host, PlayerLoggedInEvent, Registrar, RegistrationContext, ServerHost,
    SettingKey, SettingSpec, Text,
}};

const MOD_ID: &str = "{mod_id}";

#[derive(Default)]
struct Mod {{
    enabled: OnceLock<SettingKey>,
}}

#[mod_api::sunrise_mod]
impl Hooks for Mod {{
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {{
        let spec = SettingSpec::toggle(
            "enabled",
            "{mod_id}.settings.enabled",
            true,
        )
        .tooltip("{mod_id}.settings.enabled.tooltip");
        match registrar.register_setting(spec) {{
            Ok(key) => {{
                let _ = self.enabled.set(key);
                let _ = registrar.categorize_setting("enabled", "{mod_id}.settings.category");
            }}
            Err(_err) => {{ /* read_flag falls back to true */ }}
        }}
    }}

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {{
        if !host.on(MOD_ID) || !self.is_enabled(host) {{
            return;
        }}
        if let Some(player) = host.player(event.player) {{
            let _ = player.tell(host, Text::literal(greeting(event.name)));
        }}
    }}
}}

impl Mod {{
    fn is_enabled<H: Host + ?Sized>(&self, host: &H) -> bool {{
        match self.enabled.get() {{
            Some(&key) => host.setting_bool(key).unwrap_or(true),
            None => true,
        }}
    }}
}}

fn greeting(player: &str) -> String {{
    format!("{name} says hello, {{player}}!")
}}

#[cfg(test)]
mod tests {{
    #[test]
    fn greets_by_name() {{
        assert_eq!(super::greeting("Alex"), "{name} says hello, Alex!");
    }}
}}
'''
    en = {
        f"{mod_id}.settings.category": name,
        f"{mod_id}.settings.enabled": "Enabled",
        f"{mod_id}.settings.enabled.tooltip": f"Turn {name} on or off without recompiling.",
    }
    ar = {
        f"{mod_id}.settings.category": name,
        f"{mod_id}.settings.enabled": "تفعيل المود",
        f"{mod_id}.settings.enabled.tooltip": f"تشغيل أو إيقاف {name} مباشرة بدون إعادة البناء.",
    }
    return {
        "sunrise-mod.toml": manifest,
        "Cargo.toml": cargo,
        ".gitignore": "/target\n/.sunrise\n",
        "src/lib.rs": lib_rs,
        f"assets/{mod_id}/lang/en_us.json": json.dumps(en, ensure_ascii=False, indent=2) + "\n",
        f"assets/{mod_id}/lang/ar_sa.json": json.dumps(ar, ensure_ascii=False, indent=2) + "\n",
    }


def scaffold_content(mod_id: str, name: str, authors: list[str], config: dict, description: str = "") -> dict[str, str]:
    repo = config["repository"]
    license_id = config.get("license", "MIT")
    manifest = f'''id = "{mod_id}"
name = {json.dumps(name, ensure_ascii=False)}
version = "0.1.0"
description = {json.dumps(description, ensure_ascii=False)}
authors = {json.dumps(authors, ensure_ascii=False)}
license = "{license_id}"
homepage = "https://github.com/{repo}"
issues = "https://github.com/{repo}/issues"
# Content mod: data + assets only, nothing compiles and no Compile step on the phone.
side = "both"
'''
    block = {
        "template": "minecraft:amethyst_block",
        "properties": {"hardness": 2.0, "light": 15},
    }
    blockstate = {"variants": {"": {"model": f"{mod_id}:block/glowing_amethyst"}}}
    model = {
        "parent": "minecraft:block/cube_all",
        "textures": {"all": "minecraft:block/amethyst_block"},
    }
    item_def = {"model": {"type": "minecraft:model", "model": f"{mod_id}:block/glowing_amethyst"}}
    recipe = {
        "type": "minecraft:crafting_shapeless",
        "category": "building",
        "ingredients": ["minecraft:amethyst_block", "minecraft:glowstone_dust"],
        "result": {"id": f"{mod_id}:glowing_amethyst"},
    }
    loot = {
        "type": "minecraft:block",
        "pools": [
            {
                "condition": {"type": "minecraft:survives_explosion"},
                "entries": [{"type": "minecraft:item", "name": f"{mod_id}:glowing_amethyst"}],
                "rolls": 1,
            }
        ],
        "random_sequence": f"{mod_id}:blocks/glowing_amethyst",
    }
    pickaxe = {"values": [f"{mod_id}:glowing_amethyst"]}
    en = {f"block.{mod_id}.glowing_amethyst": "Glowing Amethyst"}
    ar = {f"block.{mod_id}.glowing_amethyst": "الجمشت المضيء"}
    j = lambda obj: json.dumps(obj, ensure_ascii=False, indent=2) + "\n"
    return {
        "sunrise-mod.toml": manifest,
        ".gitignore": "/target\n/.sunrise\n",
        f"assets/{mod_id}/blockstates/glowing_amethyst.json": j(blockstate),
        f"assets/{mod_id}/models/block/glowing_amethyst.json": j(model),
        f"assets/{mod_id}/items/glowing_amethyst.json": j(item_def),
        f"assets/{mod_id}/lang/en_us.json": j(en),
        f"assets/{mod_id}/lang/ar_sa.json": j(ar),
        f"data/{mod_id}/sunrise/block/glowing_amethyst.json": j(block),
        f"data/{mod_id}/recipe/glowing_amethyst.json": j(recipe),
        f"data/{mod_id}/loot_table/blocks/glowing_amethyst.json": j(loot),
        "data/minecraft/tags/block/mineable/pickaxe.json": j(pickaxe),
    }


def mod_readme(manifest: dict, meta: dict, kind: str, config: dict) -> str:
    mod_id = manifest["id"]
    target = config["target"]
    install_native = """3. Open a world, go to **Options > Mods**, enable the mod, then tap **Compile** and wait for the build to finish (Android **ARM64** + internet required).
4. **Restart the game** to load `lib<id>.so`. Re-run **Compile** after every Starling update."""
    install_content = """3. Enable it in **Options > Mods** — or pick it under **Create New World > More > Mods & Data Packs** if it adds blocks or items. No Compile step is needed."""
    return f"""# {manifest['name']}

`{mod_id}` · `{kind}` · v`{manifest['version']}` · `side = "{manifest.get('side', 'both')}"`

{meta.get('summary_en') or '_Add a short summary in `mod.json`._'}

| Field | Value |
| --- | --- |
| **Target** | {target.get('release_name', 'Starling')} (`{target.get('release_tag', '')}`) · Minecraft Java `{target.get('game', '26.3')}` |
| **Status** | `{meta.get('status', 'experimental')}` |
| **Package** | [`dist/{mod_id}.smod`](../../dist/{mod_id}.smod) |
| **License** | [{manifest.get('license', config.get('license', 'MIT'))}](../../LICENSE) |

## Features

_Describe gameplay, balance guardrails, and settings here (and keep `features_en` in `mod.json` in sync so `MODS.md` stays fresh)._

## Install on Android

1. Download [`dist/{mod_id}.smod`](../../dist/{mod_id}.smod) or build it with the command below.
2. Open the file from Downloads / your file manager with **Starling**.
{install_native if kind == 'native' else install_content}

## Check, test & package

From the repository root (Python 3.11+, no third-party packages):

```bash
python3 tools/smod.py check {mod_id}
python3 tools/smod.py build {mod_id}
python3 tools/smod.py catalog
```

See [Adding a mod](../../docs/ADD_MOD.md) for phone testing and PC-side `cargo sunrise-mod` checks.
"""


def cmd_new(args: argparse.Namespace, config: dict) -> int:
    mod_id = args.id
    if not MOD_ID_RE.match(mod_id) or (args.type == "native" and not ANDROID_CRATE_ID_RE.match(mod_id)):
        raise CheckError("mod id must match [a-z0-9_]{1,64} (native ids must also start with [a-z0-9])")
    project = ROOT / MODS_DIRNAME / mod_id
    if project.exists() and any(project.iterdir()) and not args.force:
        raise CheckError(f"{project} already exists (use --force to overwrite scaffold files)")
    project.mkdir(parents=True, exist_ok=True)
    authors = args.authors or config.get("default_authors") or ["Anonymous"]
    description = args.summary_en or args.summary_ar
    files = (
        scaffold_native(mod_id, args.name, authors, config, description)
        if args.type == "native"
        else scaffold_content(mod_id, args.name, authors, config, description)
    )
    for rel, text in files.items():
        dest = project / rel
        if dest.exists() and not args.force:
            continue
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(text, encoding="utf-8")

    meta = default_mod_json(mod_id, args.type, args.summary_ar, args.summary_en, args.theme, config)
    (project / "mod.json").write_text(json.dumps(meta, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    manifest = tomllib.loads((project / "sunrise-mod.toml").read_text(encoding="utf-8"))
    if not (project / "icon.png").exists() or args.force:
        generate_icon(project, manifest, meta, write=True)
    if not (project / "README.md").exists() or args.force:
        (project / "README.md").write_text(mod_readme(manifest, meta, args.type, config), encoding="utf-8")

    # Verify every scaffolded mod passes validation immediately.
    _, _, _, warns = validate(project, config=config)
    print(f"created {args.type} mod: {project.relative_to(ROOT)} (check: OK)")
    for w in warns:
        print(f"  warning: {w}")
    print(f"next: edit mods/{mod_id}/ then run `python3 tools/smod.py build {mod_id} && python3 tools/smod.py catalog`")
    return 0


# ---------------------------------------------------------------------------
# Catalog
# ---------------------------------------------------------------------------


def download_url(config: dict, rel: str) -> str:
    branch = config.get("download_branch") or config.get("work_branch") or config.get("default_branch", "main")
    return f"https://raw.githubusercontent.com/{config['repository']}/{branch}/{rel}"


def repo_url(config: dict, rel: str = "") -> str:
    branch = config.get("download_branch") or config.get("work_branch") or config.get("default_branch", "main")
    suffix = f"/tree/{branch}/{rel}".rstrip("/") if rel else f"/tree/{branch}"
    kind = "blob" if rel and "." in rel.rsplit("/", 1)[-1] else "tree"
    if rel:
        suffix = f"/{kind}/{branch}/{rel}"
    return f"https://github.com/{config['repository']}{suffix}"


def gather_catalog(config: dict, strict_pin: bool = False, sync_packages: bool = False) -> tuple[list[dict], list[str]]:
    entries = []
    stale: list[str] = []
    for project in discover_mods():
        files, manifest, meta, _ = validate(project, config=config, strict_pin=strict_pin)
        mod_id = manifest["id"]
        package_rel = f"dist/{mod_id}.smod"
        package_path = ROOT / package_rel
        packed = pack_bytes(files)
        verify_archive(packed)
        existing = package_path.read_bytes() if package_path.is_file() else None
        if existing != packed:
            if sync_packages:
                package_path.parent.mkdir(parents=True, exist_ok=True)
                package_path.write_bytes(packed)
                existing = packed
            else:
                stale.append(package_rel)
        sha = hashlib.sha256(packed).hexdigest()
        entries.append({
            "id": mod_id,
            "name": manifest["name"],
            "version": str(manifest["version"]),
            "kind": "native" if "native" in manifest else "content",
            "side": manifest.get("side", "client"),
            "license": manifest.get("license", config.get("license", "MIT")),
            "authors": manifest.get("authors", []),
            "summary_en": meta.get("summary_en", ""),
            "features": list(meta.get("features_en") or meta.get("features") or []),
            "tags": meta.get("tags", []),
            "status": meta.get("status", "experimental"),
            "tested_on": meta.get("tested_on", ""),
            "source": f"{MODS_DIRNAME}/{mod_id}",
            "readme": f"{MODS_DIRNAME}/{mod_id}/README.md",
            "package": package_rel if existing is not None else None,
            "size": len(packed) if existing is not None else None,
            "sha256": sha if existing is not None else None,
            "download": download_url(config, package_rel) if existing is not None else None,
        })
    return entries, stale


STATUS_LABELS = {"tested": "✅ Tested", "experimental": "🧪 Experimental", "wip": "🚧 In progress"}


def kind_label(kind: str) -> str:
    return "⚙️ `Native`" if kind == "native" else "📦 `Content`"


def render_readme_table(entries: list[dict], config: dict) -> str:
    target = config["target"]
    count_word = "mod" if len(entries) == 1 else "mods"
    lines = [
        CATALOG_START,
        f"> Generated by `python3 tools/smod.py catalog` · Target: **{target.get('release_name')}** (MC `{target.get('game')}`) · **{len(entries)}** {count_word} published",
        "",
        "| | Mod | Type | Version | Status | Download |",
        "| :---: | --- | :---: | :---: | :---: | :---: |",
    ]
    for e in entries:
        icon = (
            f'<img src="{e["source"]}/icon.png" width="40" height="40" alt="{e["name"]} icon">'
            if (ROOT / e["source"] / "icon.png").is_file()
            else "—"
        )
        name_cell = (
            f"**[{e['name']}]({e['readme']})**<br>"
            f"<sub>`{e['id']}` — {e['summary_en']}</sub>"
        )
        dl = f"[⬇️ `{e['id']}.smod`]({e['download']})" if e["download"] else "_build pending_"
        status = STATUS_LABELS.get(e["status"], e["status"])
        lines.append(
            f"| {icon} | {name_cell} | {kind_label(e['kind'])} | `{e['version']}` | {status} | {dl} |"
        )
    if not entries:
        lines.append(
            "| — | No mods published yet — scaffold one with `python3 tools/smod.py new` | — | — | — | — |"
        )
    lines.append(CATALOG_END)
    return "\n".join(lines)


def render_mods_md(entries: list[dict], config: dict) -> str:
    target = config["target"]
    out = [
        "# Mods Catalog",
        "",
        "<!-- Generated by `python3 tools/smod.py catalog`. Edit each mod's `sunrise-mod.toml` and `mod.json`, then re-run the command. -->",
        "",
        f"Unless noted in the mod description, packages target **{target.get('release_name', 'Starling')}** (`{target.get('release_tag', '')}`) · "
        f"Minecraft: Java Edition **{target.get('game', '26.3')}** · `{target.get('package_format', '.smod')}`. "
        "Machine-readable index with sizes and SHA-256 digests: [`dist/mods.json`](dist/mods.json).",
        "",
        "| Mod | ID | Type | Version | Status | Package |",
        "| --- | --- | :---: | :---: | :---: | :---: |",
    ]
    for e in entries:
        dl = f"[⬇️ Direct]({e['download']})" if e["download"] else "_not built_"
        out.append(
            f"| [{e['name']}]({e['readme']}) | `{e['id']}` | {kind_label(e['kind'])} | `{e['version']}` | "
            f"{STATUS_LABELS.get(e['status'], e['status'])} | {dl} |"
        )
    out += ["", "---", ""]

    for index, e in enumerate(entries):
        icon = (
            f'<img src="{e["source"]}/icon.png" width="48" height="48" alt="{e["name"]} icon"> '
            if (ROOT / e["source"] / "icon.png").is_file()
            else ""
        )
        status = STATUS_LABELS.get(e["status"], e["status"])
        if e["tested_on"]:
            status += f" · {e['tested_on']}"
        size = f"{e['size']:,} bytes" if e["size"] is not None else "not built"
        tags = ", ".join(f"`{t}`" for t in e["tags"]) or "—"
        out += [
            f"## {icon}{e['name']}",
            "",
            f"`{e['id']}` · v`{e['version']}` · {kind_label(e['kind'])} · `side = \"{e['side']}\"` · {e['license']}",
            "",
            e["summary_en"],
            "",
        ]
        if e["features"]:
            out += ["**Highlights**", ""]
            out += [f"- {feature}" for feature in e["features"]]
            out.append("")
        out += [
            "| Field | Details |",
            "| --- | --- |",
            f"| **Status** | {status} |",
            f"| **Tags** | {tags} |",
            f"| **Package** | [`{e['package']}`]({e['package']}) ({size}) |" if e["package"] else "| **Package** | Run `python3 tools/smod.py build " + e["id"] + "` |",
        ]
        if e["download"]:
            out.append(f"| **Direct download** | [⬇️ `{e['id']}.smod`]({e['download']}) |")
        if e["sha256"]:
            out.append(f"| **SHA-256** | `{e['sha256']}` |")
        out += [
            f"| **Guide & source** | [`{e['readme']}`]({e['readme']}) · [`{e['source']}/`]({e['source']}/) |",
            "",
        ]
        if index + 1 < len(entries):
            out += ["---", ""]
    return "\n".join(out).rstrip() + "\n"


def cmd_catalog(args: argparse.Namespace, config: dict) -> int:
    entries, stale_packages = gather_catalog(
        config, strict_pin=args.strict_pin, sync_packages=not args.check
    )
    table = render_readme_table(entries, config)
    mods_md = render_mods_md(entries, config)
    catalog_json = json.dumps(
        {
            "target": config["target"],
            "count": len(entries),
            "mods": entries,
        },
        ensure_ascii=False,
        indent=2,
    ) + "\n"

    readme_path = ROOT / "README.md"
    readme = readme_path.read_text(encoding="utf-8")
    pattern = re.compile(re.escape(CATALOG_START) + r".*?" + re.escape(CATALOG_END), re.S)
    if not pattern.search(readme):
        raise CheckError(f"README.md is missing {CATALOG_START} ... {CATALOG_END} markers")
    new_readme = pattern.sub(lambda _: table, readme, count=1)

    mods_path = ROOT / "MODS.md"
    json_path = ROOT / "dist" / "mods.json"
    old_json = json_path.read_text(encoding="utf-8") if json_path.is_file() else ""
    old_mods = mods_path.read_text(encoding="utf-8") if mods_path.is_file() else ""

    if args.check:
        stale = list(stale_packages)
        if new_readme != readme:
            stale.append("README.md catalog block")
        if old_mods != mods_md:
            stale.append("MODS.md")
        if old_json != catalog_json:
            stale.append("dist/mods.json")
        if stale:
            raise CheckError(
                f"catalog is out of date ({', '.join(stale)}); "
                "run `python3 tools/smod.py build --all && python3 tools/smod.py catalog`"
            )
        print(f"catalog: up to date ({len(entries)} mod(s))")
        return 0

    readme_path.write_text(new_readme, encoding="utf-8")
    mods_path.write_text(mods_md, encoding="utf-8")
    json_path.parent.mkdir(parents=True, exist_ok=True)
    json_path.write_text(catalog_json, encoding="utf-8")
    print(f"catalog: updated README.md, MODS.md and dist/mods.json ({len(entries)} mod(s))")
    return 0


# ---------------------------------------------------------------------------
# Target pinning (`pin`)
# ---------------------------------------------------------------------------


def rewrite_native_pin(text: str, game: str, commit: str) -> tuple[str, bool]:
    if "[native]" not in text:
        return text, False
    head, sep, tail = text.partition("[native]")
    # Stop at the next table header after [native] so nested/other tables are untouched.
    m = re.search(r"(?m)^\[", tail)
    native_body, rest = (tail[: m.start()], tail[m.start() :]) if m else (tail, "")
    new_body, n_game = re.subn(
        r'(?m)^(\s*game\s*=\s*)"[^"]*"', lambda mo: f'{mo.group(1)}"{game}"', native_body, count=1
    )
    new_body, n_sun = re.subn(
        r'(?m)^(\s*sunrise\s*=\s*)"[0-9a-fA-F]{40}"',
        lambda mo: f'{mo.group(1)}"{commit}"',
        new_body,
        count=1,
    )
    if not n_game or not n_sun:
        raise CheckError("[native] must contain game = \"...\" and sunrise = \"<40-hex>\"")
    updated = head + sep + new_body + rest
    return updated, updated != text


def cmd_pin(args: argparse.Namespace, config: dict) -> int:
    target = dict(config.get("target", {}))
    if args.commit:
        commit = args.commit.lower()
        if not HEX40_RE.match(commit):
            raise CheckError("--commit must be an exact 40-hex git revision")
        target["commit"] = commit
    if args.game:
        target["game"] = args.game
    if args.tag:
        target["release_tag"] = args.tag
    if args.release_name:
        target["release_name"] = args.release_name
    if not target.get("commit") or not HEX40_RE.match(str(target["commit"])):
        raise CheckError("starling.json target.commit must be a 40-hex revision (or pass --commit)")

    if target != config.get("target", {}):
        config["target"] = target
        CONFIG_PATH.write_text(json.dumps(config, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        print(f"target: {target.get('release_name')} ({target.get('release_tag', '')}) game={target['game']} commit={target['commit'][:10]}")

    changed = 0
    for project in discover_mods():
        path = project / "sunrise-mod.toml"
        text = path.read_text(encoding="utf-8")
        project_target = config.get("mod_targets", {}).get(project.name, target)
        updated, did_change = rewrite_native_pin(text, project_target["game"], project_target["commit"])
        if did_change:
            path.write_text(updated, encoding="utf-8")
            changed += 1
            print(f"pinned: {project.name} -> game={target['game']} sunrise={target['commit'][:10]}")
    print(f"pin: {changed} native mod(s) updated; next: `python3 tools/smod.py check --all --strict-pin && python3 tools/smod.py build --all && python3 tools/smod.py catalog`")
    return 0


def prune_orphan_packages(out_dir: Path, keep_ids: set[str]) -> list[str]:
    removed = []
    if not out_dir.is_dir():
        return removed
    for path in sorted(out_dir.glob("*.smod")):
        if MOD_ID_RE.match(path.stem) and path.stem not in keep_ids:
            path.unlink()
            removed.append(path.name)
    return removed


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------


def print_result(entry: dict) -> None:
    print(f"✔ {entry['name']} ({entry['id']} v{entry['version']}) [{entry['kind']}, side={entry['side']}]")
    print(f"  entries: {entry['entries']} · package: {entry['path']} ({entry['size']:,} bytes)")
    print(f"  sha256:  {entry['sha256']}")
    for w in entry["warnings"]:
        print(f"  warning: {w}")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)

    sub.add_parser("list", help="List mods under mods/")

    p_new = sub.add_parser("new", help="Scaffold a new native or content mod under mods/<id>/")
    p_new.add_argument("id", help="Mod id: [a-z0-9_]{1,64}")
    p_new.add_argument("--name", required=True, help="Display name shown in Options > Mods")
    p_new.add_argument("--type", choices=("native", "content"), default="native")
    p_new.add_argument("--summary", "--summary-en", dest="summary_en", default="", help="Short English summary for the catalog")
    p_new.add_argument("--summary-ar", default="", help=argparse.SUPPRESS)
    p_new.add_argument("--authors", nargs="*", default=[])
    p_new.add_argument("--theme", choices=sorted(THEMES), default="emerald")
    p_new.add_argument("--force", action="store_true")

    for cmd, help_text in (
        ("check", "Validate one or more mods without writing a package"),
        ("build", "Validate and pack mods into dist/<id>.smod"),
        ("icon", "Regenerate icon.png from each mod's mod.json icon spec"),
    ):
        p = sub.add_parser(cmd, help=help_text)
        p.add_argument("mods", nargs="*", help="Mod ids (defaults to the only mod, or use --all)")
        p.add_argument("--all", action="store_true", help="Apply to every mod under mods/")
        if cmd in ("check", "build"):
            p.add_argument("--strict-pin", action="store_true", help="Fail when [native] sunrise != starling.json commit")
        if cmd == "build":
            p.add_argument("--out-dir", type=Path, default=ROOT / "dist")

    p_pin = sub.add_parser("pin", help="Update starling.json target and align every native mod's [native] pin")
    p_pin.add_argument("--commit", help="40-hex Starling/Sunrise revision from the Starling release tag")
    p_pin.add_argument("--game", help="Minecraft Java version, e.g. 26.3")
    p_pin.add_argument("--tag", help="Starling release tag, e.g. preview-YYYY.MM.DD")
    p_pin.add_argument("--release-name", help='Display name, e.g. "Starling v0.9.1" or "Starling Preview 9"')

    p_cat = sub.add_parser("catalog", help="Regenerate README mod table, MODS.md and dist/mods.json")
    p_cat.add_argument("--check", action="store_true", help="Fail if generated catalog files or dist/*.smod are stale")
    p_cat.add_argument("--strict-pin", action="store_true")
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    config = load_config()
    try:
        if args.command == "list":
            for p in discover_mods():
                m = tomllib.loads((p / "sunrise-mod.toml").read_text(encoding="utf-8"))
                kind = "native" if "native" in m else "content"
                print(f"{m['id']:24} v{m['version']:10} {kind:8} {m['name']}")
            return 0
        if args.command == "new":
            return cmd_new(args, config)
        if args.command == "catalog":
            return cmd_catalog(args, config)
        if args.command == "pin":
            return cmd_pin(args, config)
        if args.command == "icon":
            for project in select_mods(args.mods, args.all):
                manifest = tomllib.loads((project / "sunrise-mod.toml").read_text(encoding="utf-8"))
                meta = load_mod_meta(project, manifest)
                data = generate_icon(project, manifest, meta, write=True)
                w, h = check_icon(data)
                print(f"icon: {project.name}/icon.png ({w}x{h}, {len(data)} bytes)")
            return 0
        if args.command in ("check", "build"):
            failed = 0
            projects = select_mods(args.mods, args.all)
            for project in projects:
                try:
                    if args.command == "build":
                        entry = build_mod(project, args.out_dir, config, strict_pin=args.strict_pin)
                    else:
                        files, manifest, _, warnings = validate(project, config=config, strict_pin=args.strict_pin)
                        packed = pack_bytes(files)
                        entry = {
                            "id": manifest["id"],
                            "name": manifest["name"],
                            "version": str(manifest["version"]),
                            "kind": "native" if "native" in manifest else "content",
                            "side": manifest.get("side", "client"),
                            "path": f"({len(packed):,} bytes in memory)",
                            "size": len(packed),
                            "entries": len(files),
                            "sha256": hashlib.sha256(packed).hexdigest(),
                            "warnings": warnings,
                        }
                    print_result(entry)
                except (CheckError, OSError, tomllib.TOMLDecodeError) as err:
                    failed += 1
                    print(f"✘ {project.name}: {err}", file=sys.stderr)
            if not failed and args.command == "build" and args.all and args.out_dir.resolve() == (ROOT / "dist").resolve():
                for name in prune_orphan_packages(args.out_dir, {p.name for p in projects}):
                    print(f"pruned stale package: dist/{name}")
            return 1 if failed else 0
    except (CheckError, OSError, tomllib.TOMLDecodeError) as err:
        print(f"error: {err}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
