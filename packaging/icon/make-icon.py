#!/usr/bin/env python3
"""Writes AppIcon.svg, and AppIcon-small.svg for the images of 16 and 32 pixels.

scripts/make-icon.sh runs this and makes the other icon files from them.
"""
import math
from pathlib import Path

YELLOW = "#ffd23c"


def polygon(points):
    return "M" + "L".join(f"{x:.2f},{y:.2f}" for x, y in points) + "Z"


def tile():
    """A superellipse with exponent 5."""
    def axis(value):
        return 512 + 412 * math.copysign(abs(value) ** 0.4, value)
    angles = [2 * math.pi * i / 200 for i in range(200)]
    return polygon([(axis(math.cos(t)), axis(math.sin(t))) for t in angles])


def icon(shadow, box, rows, columns, header, yellow, gap, radius):
    """A white table with a blue header and a yellow row, whose cells are apart by `gap`."""
    x0, y0, x1, y1 = box
    parts = [
        '<svg xmlns="http://www.w3.org/2000/svg" width="1024" height="1024" viewBox="0 0 1024 1024">',
        "<defs>",
        f'<path id="tile" d="{tile()}"/>',
        '<clipPath id="in-tile"><use href="#tile"/></clipPath>',
        f'<rect id="table" x="{x0}" y="{y0}" width="{x1 - x0}" height="{y1 - y0}" rx="{radius}"/>',
        '<clipPath id="in-table"><use href="#table"/></clipPath>',
        '<linearGradient id="blue" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#3f9bff"/><stop offset="1" stop-color="#0a46d8"/></linearGradient>',
        '<linearGradient id="shine" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".55"/><stop offset=".5" stop-color="#fff" stop-opacity="0"/></linearGradient>',
        '<filter id="blur-12" x="-20%" y="-20%" width="140%" height="140%" color-interpolation-filters="sRGB"><feGaussianBlur stdDeviation="12"/></filter>',
        '<filter id="blur-16" x="-20%" y="-20%" width="140%" height="140%" color-interpolation-filters="sRGB"><feGaussianBlur stdDeviation="16"/></filter>',
        "</defs>",
        '<use href="#tile" y="12" fill="#000" fill-opacity=".28" filter="url(#blur-12)"/>',
        '<use href="#tile" fill="url(#blue)"/>',
        '<g clip-path="url(#in-tile)">',
    ]
    if shadow:
        parts.append('<use href="#table" y="26" fill="#04237e" fill-opacity=".5" filter="url(#blur-16)"/>')
    parts += ['<use href="#table" fill="#8fb6f7"/>', '<g clip-path="url(#in-table)">']
    y = y0 + header
    parts.append(f'<rect x="{x0}" y="{y0}" width="{x1 - x0}" height="{header}" fill="#cfe1ff"/>')
    height = (y1 - y) / rows
    total = sum(columns)
    for row in range(rows):
        x = x0
        for share in columns:
            width = (x1 - x0) * share / total
            left = x if x == x0 else x + gap
            right = x + width
            top = y + row * height + gap
            bottom = y + (row + 1) * height
            parts.append(f'<rect x="{left:.2f}" y="{top:.2f}" width="{right - left:.2f}" height="{bottom - top:.2f}" '
                         f'fill="{YELLOW if row == yellow else "#ffffff"}"/>')
            x += width
    parts += ["</g>", "</g>", '<use href="#tile" fill="none" stroke="url(#shine)" stroke-width="4"/>', "</svg>"]
    return "\n".join(parts) + "\n"


folder = Path(__file__).parent
(folder / "AppIcon.svg").write_text(icon(
    shadow=True, box=(212, 262, 812, 772), rows=4, columns=(3, 4, 3), header=112, yellow=1, gap=18, radius=44))
# On a grid of 64 units, which is a pixel of the smallest image.
(folder / "AppIcon-small.svg").write_text(icon(
    shadow=False, box=(192, 256, 832, 768), rows=2, columns=(4, 6), header=128, yellow=0, gap=64, radius=56))
