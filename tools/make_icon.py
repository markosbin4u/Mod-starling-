#!/usr/bin/env python3
"""Generate infinite_trades/icon.png: a 16x16 pixel-art emerald infinity badge,
scaled 8x to 128x128 (nearest neighbour) and encoded as RGBA PNG with stdlib only.

Run from anywhere:  python3 tools/make_icon.py
"""

from pathlib import Path
import struct
import zlib

PALETTE = {
    ".": (0, 0, 0, 0),          # transparent corner
    "d": (19, 33, 25, 255),     # dark outer border
    "b": (42, 66, 51, 255),     # tile background (lit)
    "B": (31, 50, 38, 255),     # tile background (shaded)
    "G": (150, 255, 190, 255),  # emerald highlight
    "g": (50, 220, 115, 255),   # emerald main
    "s": (18, 145, 66, 255),    # emerald shadow
}

SPRITE = [
    "....dddddddd....",
    "..dddddddddddd..",
    ".ddbbbbbbbbBBdd.",
    "dbbbbbbbbbbbbbBd",
    "dbGGGGbbbbGGGGbd",
    "dGgbbgGbbGgbbgGd",
    "dGgbbbGGggbbbgGd",
    "dGgbbbgGGgbbbgGd",
    "dgsbbsgbbsgbbgsd",
    "dBssssbbbbssssBd",
    "dBBBBBBBBBBBBBBd",
    "dBBBBBBBBBBBBBBd",
    "dBBBBBBBBBBBBBBd",
    ".ddBBBBBBBBBBdd.",
    "..dddddddddddd..",
    "....dddddddd....",
]

SCALE = 8  # 16 * 8 = 128


def png_chunk(kind: bytes, payload: bytes) -> bytes:
    return (
        struct.pack(">I", len(payload))
        + kind
        + payload
        + struct.pack(">I", zlib.crc32(kind + payload) & 0xFFFFFFFF)
    )


def main() -> None:
    assert len(SPRITE) == 16, "sprite must have 16 rows"
    assert all(len(row) == 16 for row in SPRITE), "every sprite row must be 16 px"

    size = 16 * SCALE
    raw = bytearray()
    for row in SPRITE:
        scanline = bytearray([0])  # PNG filter type 0 (None)
        for ch in row:
            scanline.extend(PALETTE[ch] * SCALE)
        for _ in range(SCALE):
            raw.extend(scanline)

    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)  # 8-bit RGBA
    png = (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", ihdr)
        + png_chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + png_chunk(b"IEND", b"")
    )

    out = Path(__file__).resolve().parent.parent / "infinite_trades" / "icon.png"
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(png)
    print(f"wrote {out} ({size}x{size}, {len(png)} bytes)")


if __name__ == "__main__":
    main()
