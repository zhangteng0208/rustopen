# -*- coding: utf-8 -*-
"""Compose the RustOpen brand usage sheet from the rendered PNG assets."""
import os
from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
PNG = os.path.join(HERE, "png")

W, H = 1600, 1180
BG = (20, 21, 24)
PANEL = (36, 38, 42)
LIGHT = (242, 240, 236)
INK = (212, 214, 218)
AMBER = (233, 161, 59)
DIM = (110, 115, 121)
RULE = (44, 46, 50)

MONO = "C:/Windows/Fonts/consola.ttf"
MONOB = "C:/Windows/Fonts/consolab.ttf"


def font(path, size):
    return ImageFont.truetype(path, size)


def load(name, size=None):
    im = Image.open(os.path.join(PNG, name)).convert("RGBA")
    if size:
        im = im.resize((size, size), Image.LANCZOS)
    return im


def text(d, xy, s, f, fill, spacing=0):
    if not spacing:
        d.text(xy, s, font=f, fill=fill)
        return
    x, y = xy
    for ch in s:
        d.text((x, y), ch, font=f, fill=fill)
        x += d.textlength(ch, font=f) + spacing


img = Image.new("RGB", (W, H), BG)
d = ImageDraw.Draw(img)

f_h1 = font(MONOB, 30)
f_h2 = font(MONO, 19)
f_lab = font(MONO, 16)
f_panel = font(MONO, 22)
f_panel2 = font(MONO, 16)

text(d, (84, 58), "RustOpen", f_h1, INK, spacing=6)
text(d, (84, 100), "identity mark  /  v1", f_h2, DIM)

# hero icon
hero = load("rustopen-1024.png", 400)
img.paste(hero, (84, 152), hero)

mx = 540
text(d, (mx, 158), "MARK", f_lab, AMBER, spacing=3)
text(d, (mx, 188), "curly braces = code", f_h2, INK)
text(d, (mx, 218), "amber caret = the line you are writing", f_h2, INK)
text(d, (mx, 248), "the framed pair reads as a page", f_h2, INK)

text(d, (mx, 306), "PALETTE", f_lab, AMBER, spacing=3)
sw = [("#1E1F22", (30, 31, 34), "ink"), ("#D4D6DA", (212, 214, 218), "text"),
      ("#E9A13B", (233, 161, 59), "caret"), ("#F2F0EC", (242, 240, 236), "paper")]
for i, (hexv, rgb, name) in enumerate(sw):
    x = mx + i * 128
    d.rounded_rectangle([x, 336, x + 104, 406], 12, fill=rgb, outline=(58, 60, 64), width=2)
    text(d, (x, 418), hexv, f_lab, INK)
    text(d, (x, 440), name, f_lab, DIM)

text(d, (mx, 496), "SCALE", f_lab, AMBER, spacing=3)
sizes = [("rustopen-128.png", 128, "128"), ("rustopen-64.png", 64, "64"),
         ("rustopen-32.png", 32, "32"), ("rustopen-small-32.png", 32, "32*"),
         ("rustopen-small-16.png", 16, "16*")]
x = mx
for name, s, lab in sizes:
    im = load(name, s)
    img.paste(im, (x, 540 + (84 - s) // 2), im)
    text(d, (x, 632), lab, f_lab, INK if "*" not in lab else AMBER)
    x += s + 44
text(d, (mx, 658), "* small cut: thicker stroke for 32 px and below", f_lab, DIM)

# panels
d.rounded_rectangle([84, 700, 764, 892], 18, fill=LIGHT)
mk = load("mark-dark.png", 160)
img.paste(mk, (128, 716), mk)
text(d, (330, 742), "on paper", f_panel, (30, 31, 34))
text(d, (330, 780), "single-ink cut for light", f_panel2, (120, 118, 112))
text(d, (330, 804), "backgrounds, print, docs", f_panel2, (120, 118, 112))

d.rounded_rectangle([804, 700, 1516, 892], 18, fill=PANEL)
mk2 = load("mark-ink.png", 160)
img.paste(mk2, (848, 716), mk2)
text(d, (1050, 742), "on panel", f_panel, INK)
text(d, (1050, 780), "mark alone, no tile:", f_panel2, DIM)
text(d, (1050, 804), "title bar, toolbar, favicon", f_panel2, DIM)

# lockup
lk = Image.open(os.path.join(PNG, "lockup-plain.png")).convert("RGBA")
lk = lk.resize((760, 228), Image.LANCZOS)
img.paste(lk, (84, 928), lk)
text(d, (900, 960), "LOCKUP", f_lab, AMBER, spacing=3)
text(d, (900, 990), "mark + Consolas wordmark", f_h2, INK)
text(d, (900, 1020), "“Rust” in text, “Open” in caret amber", f_h2, DIM)
text(d, (900, 1050), "tracking 4 / cap-height aligned", f_h2, DIM)

d.line([84, 1128, 1516, 1128], fill=RULE, width=1)
text(d, (84, 1138), "RustOpen  /  braces + caret  /  1024 base grid  /  amber #E9A13B", f_lab, (74, 78, 84))

img.save(os.path.join(HERE, "rustopen-brand.png"))
print("ok")