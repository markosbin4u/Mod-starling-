#!/usr/bin/env python3
"""Build one native mod twice: once for the pinned Starling, once for Starling Preview 8.

A native `.smod` names the Starling commit it builds against (`[native] sunrise`), and
Compile builds it against that exact APK. Pinning one commit per package is right, but it
means a package for the stable release does not serve a phone still on a Preview.

This script produces both from one source tree without touching the checkout: it copies
the mod folder, rewrites only the pin in the copy, and builds that. Nothing under
`mods/<id>/` is modified.

    python3 tools/build_preview_variant.py schem_planner \
        --preview-commit 7a34d592d5da792abe8a003eaab564f2711a83fb --out dist/preview

Stdlib only, Python 3.11+.
"""

from __future__ import annotations

import argparse
import json
import shutil
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

import smod  # noqa: E402


def pin_of(manifest: Path) -> str:
    for line in manifest.read_text(encoding="utf-8").splitlines():
        if line.startswith("sunrise ="):
            return line.split("=", 1)[1].strip().strip('"')
    return ""


def repin(manifest: Path, commit: str) -> None:
    lines = []
    for line in manifest.read_text(encoding="utf-8").splitlines(keepends=True):
        if line.startswith("sunrise ="):
            line = f'sunrise = "{commit}"\n'
        lines.append(line)
    manifest.write_text("".join(lines), encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("mod", help="mod id under mods/, e.g. schem_planner")
    parser.add_argument("--preview-commit", required=True, help="40-hex commit of the Preview release")
    parser.add_argument("--out", type=Path, default=ROOT / "dist" / "preview", help="where the Preview build goes")

    args = parser.parse_args(argv)
    args.out = args.out if args.out.is_absolute() else (ROOT / args.out)

    if len(args.preview_commit) != 40 or any(c not in "0123456789abcdef" for c in args.preview_commit):
        parser.error("--preview-commit must be 40 lowercase hex")

    source = ROOT / "mods" / args.mod
    manifest = source / "sunrise-mod.toml"
    if not manifest.is_file():
        parser.error(f"no native mod at {source}")

    config = json.loads((ROOT / "starling.json").read_text(encoding="utf-8"))
    stable_pin = pin_of(manifest)
    if stable_pin == args.preview_commit:
        parser.error("the Preview commit is the pinned commit: nothing to vary")

    with tempfile.TemporaryDirectory(prefix="preview-variant-") as tmp:
        staging = Path(tmp) / "mods"
        staging.mkdir(parents=True)
        copy = staging / args.mod
        shutil.copytree(source, copy)
        repin(copy / "sunrise-mod.toml", args.preview_commit)
        result = smod.build_mod(copy, args.out, config)

        out = args.out / f"{args.mod}-preview8.smod"
        if out.exists():
            out.unlink()
        Path(result["path"]).rename(out)

    print(f"stable  pin {stable_pin[:10]} -> dist/{args.mod}.smod")
    print(f"preview pin {args.preview_commit[:10]} -> {out}")
    print(f"  {result['size']} bytes · sha256 {result['sha256']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
