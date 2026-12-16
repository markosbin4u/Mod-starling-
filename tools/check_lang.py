#!/usr/bin/env python3
"""Check every localized `trN` / `ui` / `ui_args` call against both language tables.

Catches three bugs that only CI would otherwise find:
  * a `trN` whose fallback or table string has the wrong number of `%s`
  * a key that is missing from `en_us.json` or `ar_sa.json`
  * the prefix trap: `tr*` adds `schem_planner.`, so a full key through `tr*`
    becomes `schem_planner.schem_planner.*` and silently renders the raw key

Usage: python3 tools/check_lang.py [mod_dir]
"""
import glob
import json
import os
import re
import sys

# Run from the repository root; the mod folder is the first argument.
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
os.chdir(ROOT)
os.chdir(sys.argv[1] if len(sys.argv) > 1 else "mods/schem_planner")

LANGS = {p: json.load(open(p)) for p in sorted(glob.glob("assets/*/lang/*.json"))}


def norm(key):
    return key if key.startswith("schem_planner.") else "schem_planner." + key


bad = []
calls = 0
for path in sorted(glob.glob("src/**/*.rs", recursive=True)):
    src = open(path).read()
    for m in re.finditer(r'\b(tr[0-9]|ui|ui_args)\s*\(\s*"([^"]+)"\s*,\s*"((?:[^"\\]|\\.)*)"', src, re.S):
        fn, key, fb = m.group(1), m.group(2), m.group(3)
        calls += 1
        line = src[: m.start()].count("\n") + 1
        prefixed = key.startswith("schem_planner.")
        if fn.startswith("tr") and prefixed:
            bad.append(f"{path}:{line} {fn} DOUBLE-PREFIX {key}")
        if fn.startswith("ui") and not prefixed:
            bad.append(f"{path}:{line} {fn} MISSING-PREFIX {key}")
        if fn.startswith("tr"):
            n = int(fn[2:])
            if fb.count("%s") != n:
                bad.append(f"{path}:{line} {fn} fallback has {fb.count('%s')} x %s :: {key}")
        for lp, lang in LANGS.items():
            v = lang.get(norm(key))
            if v is None:
                # `tr8("k", ...)` in commands.rs is a deliberate dummy that only exercises the
                # positional helper's argument order; it is not a shippable string.
                if key == "k":
                    continue
                bad.append(f"{path}:{line} MISSING {norm(key)} in {lp}")
            elif v.count("%s") != fb.count("%s"):
                bad.append(f"{path}:{line} {fn} {lp} placeholder mismatch :: {key} = {v!r}")

print(f"checked {calls} localized calls into {len(LANGS)} languages")
if bad:
    print("\n".join(bad))
    sys.exit(1)
print("all keys present, prefixes right, %s arity matches")
