#!/usr/bin/env python3
"""Optional maintainer script: render docs/assets/banner.png (1200x360).

Only this cosmetic banner script needs Pillow (`pip install Pillow`); every
mod-facing command in `tools/smod.py` uses Python's standard library alone.
Arabic text stays in README.md so the banner needs no complex text shaping.
"""

from pathlib import Path
import math

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "docs" / "assets" / "banner.png"
W, H = 1200, 360

FONT_BOLD = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
FONT_REG = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
FONT_MONO = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"


def font(path: str, size: int) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(path, size)


def lerp(a: tuple[int, int, int], b: tuple[int, int, int], t: float) -> tuple[int, int, int]:
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


def iso_cube(draw: ImageDraw.ImageDraw, cx: float, cy: float, s: float, top, left, right) -> None:
    h = s * math.sqrt(3) / 2
    draw.polygon([(cx, cy - s), (cx + h, cy - s / 2), (cx, cy), (cx - h, cy - s / 2)], fill=top)
    draw.polygon([(cx - h, cy - s / 2), (cx, cy), (cx, cy + s), (cx - h, cy + s / 2)], fill=left)
    draw.polygon([(cx + h, cy - s / 2), (cx, cy), (cx, cy + s), (cx + h, cy + s / 2)], fill=right)


def pill(draw: ImageDraw.ImageDraw, x: int, y: int, text: str, fnt, fg, border, fill) -> int:
    pad_x, pad_y = 13, 7
    box = draw.textbbox((0, 0), text, font=fnt)
    tw, th = box[2] - box[0], box[3] - box[1]
    w, h = tw + pad_x * 2, th + pad_y * 2
    draw.rounded_rectangle([x, y, x + w, y + h], radius=h // 2, fill=fill, outline=border, width=1)
    draw.text((x + pad_x, y + pad_y - box[1]), text, font=fnt, fill=fg)
    return x + w


def main() -> None:
    top_c, bot_c = (11, 20, 15), (18, 33, 25)
    img = Image.new("RGB", (W, H))
    px = img.load()
    for y in range(H):
        for x in range(W):
            t = 0.65 * (y / H) + 0.35 * (x / W)
            base = lerp(top_c, bot_c, t)
            # Soft emerald light behind the emblem and cubes.
            d1 = math.hypot(x - 130, y - 175) / 240.0
            d2 = math.hypot(x - 1060, y - 90) / 320.0
            glow = max(0.0, 1.0 - d1) ** 2 * 0.55 + max(0.0, 1.0 - d2) ** 2 * 0.25
            px[x, y] = (
                min(255, int(base[0] + 18 * glow)),
                min(255, int(base[1] + 95 * glow)),
                min(255, int(base[2] + 46 * glow)),
            )

    draw = ImageDraw.Draw(img)
    # Subtle 24px crafting-grid texture on the right half.
    for gx in range(600, W, 24):
        draw.line([(gx, 0), (gx, H)], fill=(21, 38, 29), width=1)
    for gy in range(0, H, 24):
        draw.line([(600, gy), (W, gy)], fill=(21, 38, 29), width=1)

    # Pixel-art infinity emblem from mods/infinite_trades/icon.png, upscaled 1.35x with a soft halo.
    icon_path = ROOT / "mods" / "infinite_trades" / "icon.png"
    if icon_path.is_file():
        icon = Image.open(icon_path).convert("RGBA")
        big = icon.resize((176, 176), Image.Resampling.NEAREST)
        halo = Image.new("RGBA", (W, H), (0, 0, 0, 0))
        hd = ImageDraw.Draw(halo)
        hd.rounded_rectangle([36, 86, 224, 274], radius=38, fill=(50, 220, 115, 70))
        halo = halo.filter(ImageFilter.GaussianBlur(18))
        img = Image.alpha_composite(img.convert("RGBA"), halo)
        img.alpha_composite(big, (42, 92))
        draw = ImageDraw.Draw(img)

    # Isometric gem cubes on the right: a growing mod collection.
    iso_cube(draw, 1035, 122, 56, (126, 247, 168), (31, 156, 78), (21, 112, 56))
    iso_cube(draw, 1112, 205, 40, (214, 178, 252), (128, 76, 196), (92, 52, 150))
    iso_cube(draw, 975, 232, 34, (250, 222, 120), (190, 140, 38), (142, 102, 24))

    mint = (228, 250, 236)
    soft = (150, 206, 172)
    emerald = (78, 228, 130)
    x = 252
    draw.text((x, 64), "STARLING", font=font(FONT_BOLD, 62), fill=mint)
    w_star = draw.textlength("STARLING ", font=font(FONT_BOLD, 62))
    draw.text((x + w_star, 64), "MODS", font=font(FONT_BOLD, 62), fill=emerald)

    draw.text(
        (x + 2, 140),
        "Minecraft: Java Edition 26.3  ·  Android  ·  Starling Preview / Sunrise",
        font=font(FONT_REG, 21),
        fill=soft,
    )
    draw.text(
        (x + 2, 176),
        "Bilingual mod workshop: Infinite Villager Trades & upcoming .smod mods",
        font=font(FONT_REG, 19),
        fill=(116, 165, 134),
    )

    px_x = x + 2
    f_pill = font(FONT_MONO, 15)
    for label, accent in (
        (".smod packages", emerald),
        ("Native + Content", (178, 145, 245)),
        ("AR / EN", (245, 205, 96)),
        ("MIT License", soft),
    ):
        fill = (19, 36, 27)
        border = tuple(int(c * 0.55) for c in accent)
        px_x = pill(draw, px_x, 232, label, f_pill, accent, border, fill) + 10

    # Bottom hairline accent.
    draw.rectangle([0, H - 3, W, H], fill=(34, 120, 66))
    OUT.parent.mkdir(parents=True, exist_ok=True)
    img.convert("RGB").save(OUT, format="PNG", optimize=True)
    print(f"wrote {OUT} ({W}x{H}, {OUT.stat().st_size:,} bytes)")


if __name__ == "__main__":
    main()
