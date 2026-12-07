#!/usr/bin/env python3
"""Backwards-compatible icon wrapper; delegates to `tools/smod.py icon`.

    python3 tools/make_icon.py [mod_id ...] [--all]

Each mod's icon spec lives in `mods/<id>/mod.json` (`sprite` or `monogram`).
"""

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import smod  # noqa: E402


if __name__ == "__main__":
    argv = sys.argv[1:] or ["infinite_trades"]
    raise SystemExit(smod.main(["icon", *argv]))
