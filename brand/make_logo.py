# -*- coding: utf-8 -*-
"""Build RustOpen's application icons from its raster artwork master.

The master, ``rustopen-logo.png``, is the single source of truth for the brand
shape.  Keep its artwork as-is when changing palette values: the highlighted
orange is #F77528.  Downsample with Lanczos rather than redrawing the mark for
individual sizes, so every export keeps the same silhouette and focal point.

Usage (from the repository root, with Pillow installed):
    python brand/make_logo.py
"""
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
MASTER = HERE / "rustopen-logo.png"
PNG_DIR = HERE / "png"
ICO = HERE / "rustopen.ico"

# 38 是标题栏两行行高之和：主字标 27px + 副标题 11px。
PNG_SIZES = (16, 32, 38, 48, 64, 128, 256, 512, 1024)
ICO_SIZES = (16, 32, 48, 64, 128, 256)


def render_rgba(size):
    with Image.open(MASTER) as source:
        # Flatten to opaque RGB first: the supplied tile includes its own dark
        # backdrop and corners.  We must not invent transparent regions.
        rgb = source.convert("RGB").resize((size, size), Image.Resampling.LANCZOS)
        return rgb.convert("RGBA")


def main():
    with Image.open(MASTER) as source:
        if source.size != (1024, 1024):
            raise SystemExit(f"Expected a 1024x1024 master, got {source.size}")
        if source.convert("RGB").getpixel((512, 512)) != (247, 117, 40):
            raise SystemExit("Master color drifted: expected #F77528 at the mark")

    PNG_DIR.mkdir(exist_ok=True)
    for size in PNG_SIZES:
        render_rgba(size).save(PNG_DIR / f"rustopen-{size}.png", optimize=True)

    frames = [render_rgba(size) for size in ICO_SIZES]
    # Largest frame first, with explicit, independently resampled companions
    # for each size used by Windows Explorer, the taskbar and the tray.
    frames[-1].save(
        ICO,
        format="ICO",
        sizes=[(size, size) for size in ICO_SIZES],
        append_images=frames[:-1],
    )
    print(f"Built {len(PNG_SIZES)} PNG exports and a {len(ICO_SIZES)}-frame ICO from {MASTER.name}")


if __name__ == "__main__":
    main()
