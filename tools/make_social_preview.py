"""生成 GitHub Social Preview 卡片（1280x640）。

素材：brand/png/rustopen-512.png（Rust Signal v1.0 透明圆角图标），
配色与图标系列一致：graphite #1C1E23 / cool silver #D8D9DD /
signal orange #FE7715。版本号读取自 Cargo.toml。
"""
from pathlib import Path
import re

from PIL import Image, ImageDraw, ImageFont

W, H = 1280, 640
INK = (28, 30, 35)
TEXT = (216, 217, 221)
PAPER = (240, 241, 245)
CARET = (254, 119, 21)
DIM = (148, 153, 164)
RIGHT = 1216          # 内容右边界
X = 392               # 文字起点

img = Image.new("RGB", (W, H), INK)
d = ImageDraw.Draw(img)

# 右上角极淡的点阵，避免纯色太空
for gx in range(880, W, 24):
    for gy in range(40, 260, 24):
        d.ellipse([gx, gy, gx + 2, gy + 2], fill=(43, 46, 53))

icon = Image.open("brand/png/rustopen-512.png").convert("RGBA").resize((232, 232), Image.LANCZOS)
img.paste(icon, (96, 196), icon)

d.rectangle([0, 0, W, 4], fill=CARET)

f_bold = ImageFont.truetype("C:/Windows/Fonts/consolab.ttf", 104)
f_sub = ImageFont.truetype("C:/Windows/Fonts/msyhbd.ttc", 30)
f_en = ImageFont.truetype("C:/Windows/Fonts/consola.ttf", 23)
f_chip = ImageFont.truetype("C:/Windows/Fonts/msyh.ttc", 19)
f_url = ImageFont.truetype("C:/Windows/Fonts/consola.ttf", 22)

d.text((X, 150), "Rust", font=f_bold, fill=PAPER)
d.text((X + d.textlength("Rust", font=f_bold), 150), "Open", font=f_bold, fill=CARET)

d.text((X + 4, 292), "打开日常文件：代码、配置、Markdown、图片、PDF", font=f_sub, fill=TEXT)
d.text((X + 4, 344), "one window for code, config, markdown, images and PDF", font=f_en, fill=DIM)

chips = ["语法高亮 · 22 种", "代码折叠", "查找替换", "Markdown 双栏", "PDF / 图片"]
cx, cy = X + 4, 410
for text in chips:
    tw = d.textlength(text, font=f_chip)
    cw = tw + 30
    if cx + cw > RIGHT:            # 放不下就换行
        cx, cy = X + 4, cy + 56
    d.rounded_rectangle([cx, cy, cx + cw, cy + 46], radius=10, outline=(68, 72, 82), width=2)
    d.text((cx + 16, cy + 11), text, font=f_chip, fill=TEXT)
    cx += cw + 10

d.text((X + 4, 536), "Rust + GPUI Kit · native Windows · no Electron", font=f_url, fill=DIM)

d.text((96, 566), "github.com/zhangteng0208/rustopen", font=f_url, fill=CARET)
cargo_toml = Path(__file__).resolve().parent.parent / "Cargo.toml"
version = re.search(r'^version = "([^"]+)"', cargo_toml.read_text(encoding="utf-8"), re.MULTILINE).group(1)
ver = f"v{version}"
d.text((W - 96 - d.textlength(ver, font=f_url), 566), ver, font=f_url, fill=DIM)

img.save("docs/social-preview.png", optimize=True)
print("docs/social-preview.png", img.size)
