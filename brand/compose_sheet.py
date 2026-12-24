# -*- coding: utf-8 -*-
"""Compose the RustOpen brand sheet from the Rust Signal v1.0 exports."""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
PNG = HERE / "png"

W, H = 1600, 980
BG = (15, 16, 19)
PANEL = (33, 35, 41)
INK = (216, 217, 221)
DIM = (140, 145, 155)
RULE = (48, 52, 60)
ORANGE = (254, 119, 21)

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
draw.text((84, 98), "identity mark  /  rust signal v1.0", font=subhead, fill=DIM)

hero = load(1024).resize((400, 400), Image.Resampling.LANCZOS)
sheet.paste(hero, (84, 154), hero)

mx = 540
spaced(draw, (mx, 158), "MARK", label, ORANGE, 3)
for y, copy in zip((190, 220, 250), (
    "silver curly braces + orange insert caret = reading focus",
    "one detached orange dot = the live signal",
    "graphite instrument panel / transparent rounded corners",
)):
    draw.text((mx, y), copy, font=subhead, fill=INK)

spaced(draw, (mx, 306), "PALETTE", label, ORANGE, 3)
swatches = (
    ("#FE7715", ORANGE, "signal orange"),
    ("#D8D9DD", INK, "cool silver"),
    ("#24262C", (36, 38, 44), "graphite top"),
    ("#1C1E23", (28, 30, 35), "graphite mid"),
    ("#16171B", (22, 23, 27), "graphite bottom"),
)
for index, (hex_value, rgb, name) in enumerate(swatches):
    x = mx + index * 156
    draw.rounded_rectangle([x, 336, x + 118, 406], 12, fill=rgb, outline=(64, 67, 74), width=2)
    draw.text((x, 420), hex_value, font=label, fill=INK)
    draw.text((x, 443), name, font=label, fill=DIM)

spaced(draw, (mx, 498), "SCALE", label, ORANGE, 3)
x = mx
for size in (128, 64, 48, 32, 24, 16):
    icon = load(size)
    sheet.paste(icon, (x, 542 + (128 - size) // 2), icon)
    draw.text((x, 650), str(size), font=label, fill=INK)
    x += size + 26
draw.text((mx, 684), "13 RGBA exports / standard 32-1024 / optical small at 16-24", font=label, fill=DIM)

# The same RGBA panel on both surfaces: its corners reveal the background.
left = [84, 736, 766, 892]
right = [806, 736, 1516, 892]
draw.rounded_rectangle(left, 18, fill=(242, 240, 236))
draw.rounded_rectangle(right, 18, fill=PANEL)
for box, title, line, title_color, copy_color in (
    (left, "ON LIGHT", "transparent corners / graphite panel", (30, 31, 34), (105, 102, 97)),
    (right, "ON DARK", "graphite panel / orange caret and live signal", INK, DIM),
):
    tile = load(256).resize((120, 120), Image.Resampling.LANCZOS)
    sheet.paste(tile, (box[0] + 36, 754), tile)
    draw.text((box[0] + 192, 776), title, font=body, fill=title_color)
    draw.text((box[0] + 192, 816), line, font=small, fill=copy_color)

draw.line([84, 934, 1516, 934], fill=RULE, width=1)
draw.text((84, 946), "RustOpen  /  Rust Signal v1.0  /  braces + insert caret + live dot  /  #FE7715", font=label, fill=DIM)

output = HERE / "rustopen-brand.png"
sheet.save(output, optimize=True)
print(f"{output.name} {sheet.size}")
