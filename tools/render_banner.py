#!/usr/bin/env python3
"""Optional maintainer script: render repo brand images.

Outputs:
  docs/assets/banner.png          1200x360  — top of README.md
  docs/assets/social-preview.png  1200x630  — GitHub Settings > Social preview

Only this cosmetic script uses Pillow (`pip install Pillow`); all mod tooling in
`tools/smod.py` is Python standard library only.
"""

from pathlib import Path
import math

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "docs" / "assets"

FONT_BOLD = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
FONT_REG = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
FONT_MONO = "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf"

MINT = (230, 250, 237)
SOFT = (152, 207, 173)
MUTED = (112, 163, 131)
EMERALD = (78, 228, 130)
AMETHYST = (190, 156, 248)
GOLD = (246, 208, 100)


def font(path: str, size: int) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(path, size)


def lerp(a: tuple[int, int, int], b: tuple[int, int, int], t: float) -> tuple[int, int, int]:
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


def backdrop(w: int, h: int) -> Image.Image:
    top_c, bot_c = (10, 19, 14), (17, 32, 24)
    img = Image.new("RGB", (w, h))
    px = img.load()
    for y in range(h):
        for x in range(w):
            t = 0.65 * (y / h) + 0.35 * (x / w)
            base = lerp(top_c, bot_c, t)
            d1 = math.hypot(x - 118, y - h * 0.48) / (h * 0.85)
            d2 = math.hypot(x - (w - 120), y - h * 0.22) / (h * 1.05)
            glow = max(0.0, 1.0 - d1) ** 2 * 0.55 + max(0.0, 1.0 - d2) ** 2 * 0.28
            px[x, y] = (
                min(255, int(base[0] + 18 * glow)),
                min(255, int(base[1] + 95 * glow)),
                min(255, int(base[2] + 46 * glow)),
            )
    return img


def add_grid(img: Image.Image, x0: int) -> None:
    draw = ImageDraw.Draw(img)
    w, h = img.size
    for gx in range(x0, w, 24):
        draw.line([(gx, 0), (gx, h)], fill=(20, 37, 28), width=1)
    for gy in range(0, h, 24):
        draw.line([(x0, gy), (w, gy)], fill=(20, 37, 28), width=1)


def iso_cube(draw: ImageDraw.ImageDraw, cx: float, cy: float, s: float, top, left, right) -> None:
    h = s * math.sqrt(3) / 2
    draw.polygon([(cx, cy - s), (cx + h, cy - s / 2), (cx, cy), (cx - h, cy - s / 2)], fill=top)
    draw.polygon([(cx - h, cy - s / 2), (cx, cy), (cx, cy + s), (cx - h, cy + s / 2)], fill=left)
    draw.polygon([(cx + h, cy - s / 2), (cx, cy), (cx, cy + s), (cx + h, cy + s / 2)], fill=right)


def paste_emblem(
    img: Image.Image,
    cx: int,
    cy: int,
    size: int,
    icon_rel: str = "mods/infinite_trades/icon.png",
) -> None:
    icon_path = ROOT / icon_rel
    if not icon_path.is_file():
        return
    with Image.open(icon_path) as src:
        icon = src.convert("RGBA").resize((size, size), Image.Resampling.NEAREST)
    pad = int(size * 0.07)
    halo = Image.new("RGBA", img.size, (0, 0, 0, 0))
    hd = ImageDraw.Draw(halo)
    x0, y0 = cx - size // 2 - pad, cy - size // 2 - pad
    hd.rounded_rectangle([x0, y0, x0 + size + pad * 2, y0 + size + pad * 2], radius=size // 4, fill=(50, 220, 115, 68))
    halo = halo.filter(ImageFilter.GaussianBlur(max(8, size // 10)))
    out = Image.alpha_composite(img.convert("RGBA"), halo)
    out.alpha_composite(icon, (cx - size // 2, cy - size // 2))
    img.paste(out.convert("RGB"))


def pill(draw: ImageDraw.ImageDraw, x: int, y: int, text: str, fnt, fg) -> int:
    pad_x, pad_y = 13, 7
    box = draw.textbbox((0, 0), text, font=fnt)
    tw, th = box[2] - box[0], box[3] - box[1]
    w, h = tw + pad_x * 2, th + pad_y * 2
    border = tuple(int(c * 0.55) for c in fg)
    draw.rounded_rectangle([x, y, x + w, y + h], radius=h // 2, fill=(18, 35, 26), outline=border, width=1)
    draw.text((x + pad_x, y + pad_y - box[1]), text, font=fnt, fill=fg)
    return x + w


def title(draw: ImageDraw.ImageDraw, x: int, y: int, size: int) -> None:
    f = font(FONT_BOLD, size)
    draw.text((x, y), "STARLING", font=f, fill=MINT)
    off = draw.textlength("STARLING ", font=f)
    draw.text((x + off, y), "MODS", font=f, fill=EMERALD)


def render_banner() -> Path:
    w, h = 1200, 360
    img = backdrop(w, h)
    add_grid(img, 620)
    paste_emblem(img, 128, 180, 176)
    draw = ImageDraw.Draw(img)

    iso_cube(draw, 1045, 118, 56, (126, 247, 168), (31, 156, 78), (21, 112, 56))
    iso_cube(draw, 1120, 206, 40, (218, 186, 255), (128, 76, 196), (92, 52, 150))
    iso_cube(draw, 978, 236, 34, (252, 226, 128), (190, 140, 38), (142, 102, 24))

    x = 246
    title(draw, x, 56, 62)
    draw.text((x + 2, 134), "Open-source .smod mods for Starling Preview", font=font(FONT_BOLD, 23), fill=MINT)
    draw.text(
        (x + 2, 170),
        "Litematica v0.3.6  ·  Infinite Villager Trades v0.1.0  ·  MC 26.3 on Android",
        font=font(FONT_REG, 18),
        fill=SOFT,
    )

    px = x + 2
    f_pill = font(FONT_MONO, 14)
    for label, color in (
        ("Preview 8 / API 0.2", EMERALD),
        ("EN / AR", AMETHYST),
        ("Zero-dep CLI", GOLD),
        ("MIT", SOFT),
    ):
        px = pill(draw, px, 226, label, f_pill, color) + 10

    draw.rectangle([0, h - 3, w, h], fill=(34, 120, 66))
    out = ASSETS / "banner.png"
    img.save(out, format="PNG", optimize=True)
    return out


def render_social() -> Path:
    w, h = 1200, 630
    img = backdrop(w, h)
    add_grid(img, 720)
    paste_emblem(img, 126, 204, 176)
    draw = ImageDraw.Draw(img)

    iso_cube(draw, 1062, 132, 62, (126, 247, 168), (31, 156, 78), (21, 112, 56))
    iso_cube(draw, 1132, 238, 44, (218, 186, 255), (128, 76, 196), (92, 52, 150))
    iso_cube(draw, 986, 252, 38, (252, 226, 128), (190, 140, 38), (142, 102, 24))

    x = 252
    title(draw, x, 76, 68)
    draw.text((x + 2, 164), "Open-source .smod mods for Starling Preview", font=font(FONT_BOLD, 25), fill=MINT)
    draw.text(
        (x + 2, 206),
        "Minecraft: Java Edition 26.3 on Android · Touch-first · EN / AR · MIT",
        font=font(FONT_REG, 20),
        fill=SOFT,
    )

    # Featured mod card: Litematica (unofficial port) + second shipped mod line.
    card = [64, 296, 1136, 548]
    draw.rounded_rectangle(card, radius=22, fill=(14, 28, 20), outline=(38, 78, 52), width=2)
    paste_emblem(img, 1022, 392, 112, "mods/schem_planner/icon.png")
    draw = ImageDraw.Draw(img)
    draw.text((92, 316), "FEATURED MOD  ·  SCHEMATIC HOLOGRAM & BUILD ASSIST", font=font(FONT_MONO, 14), fill=EMERALD)
    draw.text((92, 344), "Litematica  v0.3.6", font=font(FONT_BOLD, 32), fill=MINT)
    draw.text(
        (92, 392),
        "Unofficial Litematica-inspired port (not affiliated with masa)",
        font=font(FONT_REG, 19),
        fill=SOFT,
    )
    draw.text(
        (92, 424),
        "Easy Place ON by default · short phone HUD · quiet pause chat",
        font=font(FONT_REG, 19),
        fill=MINT,
    )
    draw.text(
        (92, 456),
        "Also inside: Infinite Villager Trades v0.1.0 — unlimited fair trades",
        font=font(FONT_REG, 18),
        fill=MUTED,
    )
    draw.text(
        (92, 504),
        "Preview 8 · MC 26.3 · Android ARM64 · .smod (experimental)",
        font=font(FONT_MONO, 15),
        fill=GOLD,
    )

    draw.text((64, 572), "mods/  ·  tools/smod.py  ·  dist/*.smod", font=font(FONT_MONO, 16), fill=MUTED)
    right = "Starling Preview 8 · Sunrise 7a34d592"
    rw = draw.textlength(right, font=font(FONT_MONO, 16))
    draw.text((1136 - rw, 572), right, font=font(FONT_MONO, 16), fill=MUTED)
    draw.rectangle([0, h - 4, w, h], fill=(34, 120, 66))

    out = ASSETS / "social-preview.png"
    img.save(out, format="PNG", optimize=True)
    return out


def main() -> None:
    ASSETS.mkdir(parents=True, exist_ok=True)
    for path in (render_banner(), render_social()):
        with Image.open(path) as im:
            print(f"wrote {path.relative_to(ROOT)} ({im.width}x{im.height}, {path.stat().st_size:,} bytes)")


if __name__ == "__main__":
    main()
