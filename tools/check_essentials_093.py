#!/usr/bin/env python3
"""Check Essentials with only the v0.9.3 SDK and a temporary staging folder."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
ID = "starling_essentials"
with tempfile.TemporaryDirectory(prefix="essentials-093-") as tmp:
    stage = Path(tmp)
    shutil.copytree(ROOT / "mods" / ID, stage / "mods" / ID,
                    ignore=shutil.ignore_patterns("target", ".sunrise"))
    cfg = json.loads((ROOT / "starling.json").read_text(encoding="utf-8"))
    cfg["target"].update(cfg["mod_targets"][ID])
    (stage / "starling.json").write_text(json.dumps(cfg), encoding="utf-8")
    sys.exit(subprocess.call([sys.executable, str(ROOT / "tools/native_sdk_check.py"),
                              "--repo-root", str(stage), "run", "--work", str(stage / "check"), "--mod", ID]))
