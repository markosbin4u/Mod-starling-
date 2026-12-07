#!/usr/bin/env python3
"""Backwards-compatible wrapper around `tools/smod.py`.

Prefer the multi-mod CLI:
    python3 tools/smod.py check --all
    python3 tools/smod.py build --all
    python3 tools/smod.py catalog

Legacy usage still works:
    python3 build_smod.py [--project mods/infinite_trades] [--out dist/infinite_trades.smod]
"""

from __future__ import annotations

import argparse
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parent / "tools"))
import smod  # noqa: E402


def main(argv: list[str] | None = None) -> int:
    root = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--project", type=Path, default=root / "mods" / "infinite_trades")
    parser.add_argument("--out", type=Path, default=root / "dist" / "infinite_trades.smod")
    parser.add_argument("--strict-pin", action="store_true")
    args = parser.parse_args(argv)

    config = smod.load_config(root)
    project = args.project.resolve()
    out = args.out.resolve()
    try:
        entry = smod.build_mod(project, out.parent, config, strict_pin=args.strict_pin)
        if out != entry["path"]:
            out.write_bytes(entry["path"].read_bytes())
            entry["path"] = out
    except (smod.CheckError, OSError) as err:
        print(f"error: {err}", file=sys.stderr)
        return 1

    print("check: OK")
    print(f"  mod:      {entry['name']} ({entry['id']} v{entry['version']}) [{entry['kind']}]")
    print(f"  side:     {entry['side']}")
    print(f"  files:    {entry['entries']} entries")
    print(f"  package:  {entry['path']} ({entry['size']:,} bytes)")
    print(f"  sha256:   {entry['sha256']}")
    for warning in entry["warnings"]:
        print(f"  warning:  {warning}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
