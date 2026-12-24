# -*- coding: utf-8 -*-
"""Build RustOpen's Rust Signal v1.0 icons from the two SVG masters.

The standard master is used for 32 px and above.  At 16, 20 and 24 px the
optical-small master thickens the braces, widens the counters and enlarges
the orange signal dot.  Both are rasterized at 4096 px and downsampled with
alpha-correct Lanczos so the transparent corners never acquire dark fringes.

Requires Pillow and ImageMagick 7 with the librsvg delegate.  Set MAGICK to
magick.exe if it is not on PATH.

Usage (from the repository root):
    python brand/make_logo.py
"""
from __future__ import annotations

import os
import shutil
import subprocess
import tempfile
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
MASTERS = HERE / "masters"
PNG_DIR = HERE / "png"
ICO = HERE / "rustopen.ico"
LOGO = HERE / "rustopen-logo.png"

PNG_SIZES = (16, 20, 24, 32, 38, 40, 48, 64, 96, 128, 256, 512, 1024)
ICO_SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)
SMALL_SIZES = {16, 20, 24}
MASTER_SIZE = 1024
RASTER_SIZE = 4096

# Shared design tokens from Rust Signal v1.0.
TILE_X = TILE_Y = 64
TILE_SIZE = 896
TILE_RADIUS = 224
PANEL_TOP = "#24262C"
PANEL_MID = "#1C1E23"
PANEL_BOTTOM = "#16171B"
SILVER = "#D8D9DD"
ORANGE = "#FE7715"

STROKE = 88
CURSOR_TOP = 324
CURSOR_BOTTOM = 700
CURSOR_HEIGHT = CURSOR_BOTTOM - CURSOR_TOP
CURSOR_RADIUS = 40
DOT_CX, DOT_CY, DOT_R = 816, 208, 42

# Optical compensation for the smallest tray and Explorer sizes.
SMALL_STROKE = 104
SMALL_CURSOR_TOP = 320
SMALL_CURSOR_BOTTOM = 704
SMALL_CURSOR_HEIGHT = SMALL_CURSOR_BOTTOM - SMALL_CURSOR_TOP
SMALL_DOT_R = 56

RUSTOPEN_LEFT_BRACE = (
    "M 366 292 C 316 292 272 324 272 392 L 272 458 "
    "C 272 486 252 504 220 512 C 252 520 272 538 272 566 "
    "L 272 632 C 272 700 316 732 366 732"
)
RUSTOPEN_RIGHT_BRACE = (
    "M 658 292 C 708 292 752 324 752 392 L 752 458 "
    "C 752 486 772 504 804 512 C 772 520 752 538 752 566 "
    "L 752 632 C 752 700 708 732 658 732"
)
RUSTOPEN_ARTWORK = f"""  <g id="mark" fill="none">
    <!-- RustOpen: scope braces frame an insert-caret. Silver = content, orange = cursor. -->
    <g id="braces" stroke="{SILVER}" stroke-width="{STROKE}" stroke-linecap="round" stroke-linejoin="round">
      <path d="{RUSTOPEN_LEFT_BRACE}"/>
      <path d="{RUSTOPEN_RIGHT_BRACE}"/>
    </g>
    <rect id="caret" x="468" y="{CURSOR_TOP}" width="{STROKE}" height="{CURSOR_HEIGHT}" rx="{CURSOR_RADIUS}" fill="{ORANGE}"/>
  </g>"""

RUSTOPEN_SMALL_LEFT_BRACE = (
    "M 338 300 C 292 300 246 332 246 394 L 246 446 "
    "C 246 476 224 496 186 512 C 224 528 246 548 246 578 "
    "L 246 630 C 246 692 292 724 338 724"
)
RUSTOPEN_SMALL_RIGHT_BRACE = (
    "M 686 300 C 732 300 778 332 778 394 L 778 446 "
    "C 778 476 800 496 838 512 C 800 528 778 548 778 578 "
    "L 778 630 C 778 692 732 724 686 724"
)
RUSTOPEN_SMALL_ARTWORK = f"""  <g id="mark-optical-small" fill="none">
    <!-- Optical small: heavier silver braces, wider counters and a broader orange caret. -->
    <g id="braces" stroke="{SILVER}" stroke-width="{SMALL_STROKE}" stroke-linecap="round" stroke-linejoin="round">
      <path d="{RUSTOPEN_SMALL_LEFT_BRACE}"/>
      <path d="{RUSTOPEN_SMALL_RIGHT_BRACE}"/>
    </g>
    <rect id="caret" x="456" y="{SMALL_CURSOR_TOP}" width="112" height="{SMALL_CURSOR_HEIGHT}" rx="48" fill="{ORANGE}"/>
  </g>"""

STANDARD_TITLE = "RustOpen — scope brace caret"
STANDARD_DESCRIPTION = (
    "RustOpen icon: silver curly braces and an orange insert caret on a charcoal "
    "rounded panel, with the Rust Signal orange dot."
)
SMALL_TITLE = "RustOpen — optical small scope brace caret"
SMALL_DESCRIPTION = (
    "Optical small RustOpen icon for 16, 20 and 24 pixel targets: heavier silver "
    "braces, broader orange caret and a larger Rust Signal dot."
)


def panel_layer() -> str:
    return f"""  <!-- Instrument panel: shared shell, gradient, edge light -->
  <defs>
    <linearGradient id="panel" x1="0" y1="{TILE_Y}" x2="0" y2="{TILE_Y + TILE_SIZE}" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="{PANEL_TOP}"/>
      <stop offset="0.48" stop-color="{PANEL_MID}"/>
      <stop offset="1" stop-color="{PANEL_BOTTOM}"/>
    </linearGradient>
    <linearGradient id="edge" x1="0" y1="{TILE_Y}" x2="0" y2="{TILE_Y + TILE_SIZE}" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#FFFFFF" stop-opacity="0.14"/>
      <stop offset="0.45" stop-color="#FFFFFF" stop-opacity="0.035"/>
      <stop offset="1" stop-color="#FFFFFF" stop-opacity="0.02"/>
    </linearGradient>
    <clipPath id="tile-clip">
      <rect x="{TILE_X}" y="{TILE_Y}" width="{TILE_SIZE}" height="{TILE_SIZE}" rx="{TILE_RADIUS}"/>
    </clipPath>
  </defs>
  <g id="panel">
    <rect x="{TILE_X}" y="{TILE_Y}" width="{TILE_SIZE}" height="{TILE_SIZE}" rx="{TILE_RADIUS}" fill="url(#panel)"/>
    <g clip-path="url(#tile-clip)">
      <rect x="{TILE_X}" y="{TILE_Y}" width="{TILE_SIZE}" height="{TILE_SIZE}" rx="{TILE_RADIUS}" fill="none" stroke="url(#edge)" stroke-width="8"/>
    </g>
  </g>"""


def wrap_svg(title: str, description: str, artwork: str, dot_radius: int = DOT_R) -> str:
    return f"""<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="{MASTER_SIZE}" height="{MASTER_SIZE}" viewBox="0 0 {MASTER_SIZE} {MASTER_SIZE}" role="img" aria-labelledby="title desc">
  <title id="title">{title}</title>
  <desc id="desc">{description}</desc>
{panel_layer()}
{artwork}
  <!-- The family signal: same position and colour in every icon; radius is optically adjusted at 16-24px -->
  <circle id="signal" cx="{DOT_CX}" cy="{DOT_CY}" r="{dot_radius}" fill="{ORANGE}"/>
</svg>
"""


def find_magick() -> str:
    candidates = (
        os.environ.get("MAGICK"),
        shutil.which("magick"),
        r"C:\Program Files\ImageMagick-7.1.2-Q16-HDRI\magick.exe",
        r"C:\Program Files\ImageMagick-7.1.2-Q16\magick.exe",
    )
    for candidate in candidates:
        if candidate and Path(candidate).is_file():
            return candidate
    raise RuntimeError("ImageMagick 7 (magick.exe) not found; set MAGICK to its full path.")


def write_masters() -> None:
    MASTERS.mkdir(parents=True, exist_ok=True)
    standard = wrap_svg(STANDARD_TITLE, STANDARD_DESCRIPTION, RUSTOPEN_ARTWORK)
    small = wrap_svg(SMALL_TITLE, SMALL_DESCRIPTION, RUSTOPEN_SMALL_ARTWORK, SMALL_DOT_R)
    (MASTERS / "rustopen.svg").write_text(standard, encoding="utf-8", newline="\n")
    (MASTERS / "rustopen-small.svg").write_text(small, encoding="utf-8", newline="\n")


def rasterize(magick: str, svg: Path, pixmap: Path) -> Image.Image:
    """Render a vector master at 4x resolution on a transparent canvas."""
    subprocess.run(
        [
            magick, "-background", "none", "-density", "384", str(svg),
            "-strip", "-depth", "8", f"PNG32:{pixmap}",
        ],
        check=True,
    )
    with Image.open(pixmap) as image:
        image.load()
        if image.size != (RASTER_SIZE, RASTER_SIZE):
            raise RuntimeError(f"Unexpected raster size {image.size} for {svg.name}")
        return image.convert("RGBA")


def lanczos_downsample(image: Image.Image, size: int) -> Image.Image:
    """Alpha-correct high-quality downsample (premultiplied RGBa)."""
    if image.size == (size, size):
        return image.copy()
    return image.convert("RGBa").resize((size, size), Image.Resampling.LANCZOS).convert("RGBA")


def build_icon(magick: str) -> None:
    PNG_DIR.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="rustopen-icons-") as temporary:
        hi = rasterize(magick, MASTERS / "rustopen.svg", Path(temporary) / "raster.png")
        hi_small = rasterize(magick, MASTERS / "rustopen-small.svg", Path(temporary) / "raster-small.png")
        frames = {}
        for size in PNG_SIZES:
            source = hi_small if size in SMALL_SIZES else hi
            frame = lanczos_downsample(source, size)
            frames[size] = frame
            frame.save(PNG_DIR / f"rustopen-{size}.png", optimize=True)

    # Supply every ICO frame explicitly so Windows gets the optical-small art
    # at 16/20/24 and the standard vector render at every larger size.
    frames[ICO_SIZES[-1]].save(
        ICO,
        format="ICO",
        sizes=[(size, size) for size in ICO_SIZES],
        append_images=[frames[size] for size in ICO_SIZES[:-1]],
    )
    # Stable path for the brand sheet, README and social preview.
    shutil.copyfile(PNG_DIR / f"rustopen-{MASTER_SIZE}.png", LOGO)


def main() -> None:
    magick = find_magick()
    write_masters()
    build_icon(magick)
    print(f"Built {len(PNG_SIZES)} RGBA PNGs and a {len(ICO_SIZES)}-frame ICO in {HERE}")


if __name__ == "__main__":
    main()
