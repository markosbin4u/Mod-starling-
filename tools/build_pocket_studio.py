#!/usr/bin/env python3
"""Build the portable, source-only Pocket Discs Studio ZIP."""
from pathlib import Path
from smod import pack_bytes

ROOT = Path(__file__).resolve().parents[1]
SOURCES = ('tools/smod.py', 'tools/pocket_discs.py', 'tools/pocket_studio.py',
           'tools/pocket_studio/index.html', 'tools/pocket_studio/studio.css', 'tools/pocket_studio/studio.js')
if __name__ == '__main__':
    files = {name: (ROOT / name).read_bytes() for name in SOURCES}
    files['README.md'] = (ROOT / 'tools/pocket_studio/README.md').read_bytes()
    files['LICENSE'] = (ROOT / 'LICENSE').read_bytes()
    dest = ROOT / 'dist/Pocket-Discs-Studio.zip'
    dest.write_bytes(pack_bytes(files))
    print(dest)
