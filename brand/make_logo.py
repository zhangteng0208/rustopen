# -*- coding: utf-8 -*-
"""RustOpen logo generator.

Mark = pair of curly braces (code) facing each other, forming a page-like frame,
with a single amber caret between them (an editor cursor / unsaved buffer).
Geometry is exact so the icon stays crisp from 1024px down to 16px.
"""
import math
import os

S = 1024  # design canvas

BG = "#1E1F22"       # 正文底色
TILE_EDGE = "#2B2D31"  # 极细内描边，让深色底在深色桌面上仍能看出边界
INK = "#D4D6DA"      # 正文前景色，用作标记主色
AMBER = "#E9A13B"    # 未保存琥珀点 / 光标

STROKE = 54

def brace(cx, y0, y1, tip, nub, opening):
    """Return path data for a curly brace whose spine is at x=cx.

    opening = +1 : opens to the right  ->  '{'
    opening = -1 : opens to the left   ->  '}'
    """
    m = (y0 + y1) / 2.0
    h = y1 - y0
    # control lengths scale with height so the curves stay balanced
    c1 = h * 0.075   # vertical reach of the hook curve
    c2 = h * 0.055
    arm = h * 0.115  # straight spine segment next to the hook
    o = opening
    p = []
    p.append(f"M {cx + o * tip:.2f} {y0:.2f}")
    p.append(f"C {cx + o * tip * 0.35:.2f} {y0:.2f} {cx:.2f} {y0 + c1 * 0.55:.2f} {cx:.2f} {y0 + c1:.2f}")
    p.append(f"L {cx:.2f} {m - arm:.2f}")
    p.append(f"C {cx:.2f} {m - c2 * 0.55:.2f} {cx - o * nub * 0.45:.2f} {m - c2 * 1.05:.2f} {cx - o * nub:.2f} {m:.2f}")
    p.append(f"C {cx - o * nub * 0.45:.2f} {m + c2 * 1.05:.2f} {cx:.2f} {m + c2 * 0.55:.2f} {cx:.2f} {m + arm:.2f}")
    p.append(f"L {cx:.2f} {y1 - c1:.2f}")
    p.append(f"C {cx:.2f} {y1 - c1 * 0.55:.2f} {cx + o * tip * 0.35:.2f} {y1:.2f} {cx + o * tip:.2f} {y1:.2f}")
    return " ".join(p)


def mark_body(scale=1.0, dx=0.0, dy=0.0, ink=INK, amber=AMBER, stroke=STROKE):
    # vertical extent
    y0, y1 = 262.0, 762.0
    # spines
    lsx, rsx = 372.0, 652.0
    tip, nub = 74.0, 62.0
    cy0, cy1 = 404.0, 620.0
    cw = 56.0
    g = [
        f'<g stroke="{ink}" stroke-width="{stroke}" fill="none" '
        f'stroke-linecap="round" stroke-linejoin="round">',
        f'<path d="{brace(lsx, y0, y1, tip, nub, +1)}"/>',
        f'<path d="{brace(rsx, y0, y1, tip, nub, -1)}"/>',
        "</g>",
        f'<rect x="{512 - cw / 2:.2f}" y="{cy0:.2f}" width="{cw:.2f}" height="{cy1 - cy0:.2f}" '
        f'rx="{cw / 2:.2f}" fill="{amber}"/>',
    ]
    if scale == 1.0 and dx == 0.0 and dy == 0.0:
        return "\n  ".join(g)
    return f'<g transform="translate({dx},{dy}) scale({scale})">\n  ' + "\n  ".join(g) + "\n</g>"


def icon_svg(size=S, radius=224, transparent=False):
    bg = "none" if transparent else BG
    edge = "" if transparent else (
        f'<rect x="1" y="1" width="{S-2}" height="{S-2}" rx="{radius-1}" fill="none" '
        f'stroke="{TILE_EDGE}" stroke-width="2"/>'
    )
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 {S} {S}">
  <rect width="{S}" height="{S}" rx="{radius}" fill="{bg}"/>
  {edge}
  {mark_body()}
</svg>
'''


def mark_svg():
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="{S}" height="{S}" viewBox="0 0 {S} {S}">
  {mark_body()}
</svg>
'''


def mark_ink_svg():
    """For light backgrounds: everything in near-black, amber kept as accent."""
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="{S}" height="{S}" viewBox="0 0 {S} {S}">
  {mark_body(ink="#1E1F22", amber="#C97A14")}
</svg>
'''


def icon_svg_small():
    """Tuned for 16-32 px: thicker strokes, shorter braces, wider caret."""
    y0, y1 = 286.0, 738.0
    lsx, rsx = 352.0, 672.0
    tip, nub = 96.0, 66.0
    cy0, cy1 = 412.0, 612.0
    cw = 72.0
    body = "\n  ".join([
        f'<g stroke="{INK}" stroke-width="80" fill="none" stroke-linecap="round" stroke-linejoin="round">',
        f'<path d="{brace(lsx, y0, y1, tip, nub, +1)}"/>',
        f'<path d="{brace(rsx, y0, y1, tip, nub, -1)}"/>',
        "</g>",
        f'<rect x="{512 - cw / 2:.2f}" y="{cy0:.2f}" width="{cw:.2f}" height="{cy1 - cy0:.2f}" '
        f'rx="{cw / 2:.2f}" fill="{AMBER}"/>',
    ])
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="{S}" height="{S}" viewBox="0 0 {S} {S}">
  <rect width="{S}" height="{S}" rx="224" fill="{BG}"/>
  {body}
</svg>
'''


def lockup_svg(with_bg=True):
    """Horizontal lockup: mark + wordmark. Font: Consolas (fallback monospace)."""
    bg = f'<rect width="1600" height="480" fill="{BG}"/>' if with_bg else ""
    return f'''<svg xmlns="http://www.w3.org/2000/svg" width="1600" height="480" viewBox="0 0 1600 480">
  {bg}
  <g transform="translate(96,64) scale(0.34)">{mark_body()}</g>
  <text x="480" y="286" font-family="Consolas, 'Cascadia Mono', monospace" font-size="132"
        letter-spacing="4" fill="{INK}">Rust<tspan fill="{AMBER}">Open</tspan></text>
</svg>
'''


out = os.path.dirname(os.path.abspath(__file__))
files = {
    "rustopen-icon.svg": icon_svg(),
    "rustopen-icon-small.svg": icon_svg_small(),
    "rustopen-mark.svg": mark_svg(),
    "rustopen-mark-dark.svg": mark_ink_svg(),
    "rustopen-lockup.svg": lockup_svg(),
    "rustopen-lockup-plain.svg": lockup_svg(False),
}
for name, body in files.items():
    with open(os.path.join(out, name), "w", encoding="utf-8") as f:
        f.write(body)
print("wrote:", ", ".join(files))