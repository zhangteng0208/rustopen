# -*- coding: utf-8 -*-
"""Compose the RustOpen brand sheet from the canonical raster icon exports."""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
PNG = HERE / "png"

W, H = 1600, 980
BG = (16, 17, 20)
PANEL = (27, 29, 33)
INK = (216, 217, 221)
DIM = (132, 137, 146)
RULE = (48, 51, 57)
ORANGE = (247, 117, 40)

MONO = "C:/Windows/Fonts/consola.ttf"
MONOB = "C:/Windows/Fonts/consolab.ttf"


def font(name, size):
    return ImageFont.truetype(name, size)


def load(size):
    path = PNG / f"rustopen-{size}.png"
    with Image.open(path) as source:
        return source.convert("RGBA")


def spaced(draw, xy, value, face, fill, spacing=0):
    x, y = xy
    for char in value:
        draw.text((x, y), char, font=face, fill=fill)
        x += draw.textlength(char, font=face) + spacing


sheet = Image.new("RGB", (W, H), BG)
draw = ImageDraw.Draw(sheet)
head = font(MONOB, 30)
subhead = font(MONO, 19)
label = font(MONO, 16)
body = font(MONO, 22)
small = font(MONO, 16)

spaced(draw, (84, 54), "RustOpen", head, INK, 6)
draw.text((84, 98), "identity mark  /  raster master", font=subhead, fill=DIM)

hero = load(1024).resize((400, 400), Image.Resampling.LANCZOS)
sheet.paste(hero, (84, 154), hero)

mx = 540
spaced(draw, (mx, 158), "MARK", label, ORANGE, 3)
for y, copy in zip((190, 220, 250), (
    "silver curly braces + orange caret = code in focus",
    "one detached dot = the next idea, still being written",
    "charcoal tile, generously rounded, black corners",
)):
    draw.text((mx, y), copy, font=subhead, fill=INK)

spaced(draw, (mx, 306), "PALETTE", label, ORANGE, 3)
swatches = (
    ("#191A1E", (25, 26, 30), "charcoal"),
    ("#D8D9DD", (216, 217, 221), "silver"),
    ("#F77528", ORANGE, "signal orange"),
    ("#000000", (0, 0, 0), "black"),
)
for index, (hex_value, rgb, name) in enumerate(swatches):
    x = mx + index * 156
    draw.rounded_rectangle([x, 336, x + 118, 406], 12, fill=rgb, outline=(64, 67, 74), width=2)
    draw.text((x, 420), hex_value, font=label, fill=INK)
    draw.text((x, 443), name, font=label, fill=DIM)

spaced(draw, (mx, 498), "SCALE", label, ORANGE, 3)
x = mx
for size in (128, 64, 32, 16):
    icon = load(size)
    sheet.paste(icon, (x, 542 + (96 - size) // 2), icon)
    draw.text((x, 650), str(size), font=label, fill=INK)
    x += size + 44
draw.text((mx, 684), "one master / Lanczos downsample / opaque tile", font=label, fill=DIM)

# The same supplied tile on two backgrounds: its corners are part of the art.
left = [84, 736, 766, 892]
right = [806, 736, 1516, 892]
draw.rounded_rectangle(left, 18, fill=(242, 240, 236))
draw.rounded_rectangle(right, 18, fill=PANEL)
for box, title, line, title_color, copy_color in (
    (left, "ON LIGHT", "the opaque black corners stay intact", (30, 31, 34), (105, 102, 97)),
    (right, "ON DARK", "charcoal tile / warm signal at the centre", INK, DIM),
):
    tile = load(256).resize((120, 120), Image.Resampling.LANCZOS)
    sheet.paste(tile, (box[0] + 36, 754), tile)
    draw.text((box[0] + 192, 776), title, font=body, fill=title_color)
    draw.text((box[0] + 192, 816), line, font=small, fill=copy_color)

draw.line([84, 934, 1516, 934], fill=RULE, width=1)
draw.text((84, 946), "RustOpen  /  braces + caret + dot  /  icon master 1024  /  orange #F77528", font=label, fill=DIM)

output = HERE / "rustopen-brand.png"
sheet.save(output, optimize=True)
print(f"{output.name} {sheet.size}")
