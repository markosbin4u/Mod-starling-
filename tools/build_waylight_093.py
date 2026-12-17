#!/usr/bin/env python3
"""Build and optionally stage-check Waylight for Starling 0.9.3 in isolation."""
from __future__ import annotations

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

import smod

ROOT = Path(__file__).resolve().parent.parent
PIN = "e8f7d1528fd3384287110e52b62f770e0bae0df6"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-sdk", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="waylight-093-") as tmp:
        stage = Path(tmp)
        project = stage / "mods" / "waylight"
        shutil.copytree(ROOT / "mods" / "waylight", project, ignore=shutil.ignore_patterns(".sunrise", "target"))
        config = json.loads((ROOT / "starling.json").read_text(encoding="utf-8"))
        config["target"].update(commit=PIN, release_name="Starling v0.9.3", release_tag="v0.9.3")
        (stage / "starling.json").write_text(json.dumps(config), encoding="utf-8")
        manifest = project / "sunrise-mod.toml"
        manifest_text, _ = smod.rewrite_native_pin(manifest.read_text(encoding="utf-8"), "26.3", PIN)
        manifest.write_text(manifest_text, encoding="utf-8")
        result = smod.build_mod(project, stage / "dist", config, strict_pin=True)
        output = ROOT / "dist" / "starling-0.9.3" / "waylight.smod"
        output.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(result["path"], output)
        print(f"{output.relative_to(ROOT)}: {result['size']} bytes · SHA-256 {result['sha256']}", flush=True)
        if args.check_sdk:
            return subprocess.call([sys.executable, str(ROOT / "tools" / "native_sdk_check.py"), "--repo-root", str(stage),
                                    "run", "--work", str(stage / "check"), "--mod", "waylight"])
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
