#!/usr/bin/env python3
"""Draw assets/icon.png (1024 px) to match assets/icon.svg, using Pillow only.

Then: (cd ui && npx tauri icon ../assets/icon.png -o ../src-tauri/icons)   (.ico, .icns, PNG sizes)
The design: a gold-to-ember beamed note pair inside a dark glass rounded square.
"""
import math
from pathlib import Path
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
S = 4  # draw at 4x and shrink, for smooth edges
N = 1024 * S
GOLD, EMBER = "#D9A441", "#E5573B"


def hexrgb(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5))


def lerp(a, b, t):
    return tuple(round(a[i] + (b[i] - a[i]) * t) for i in range(3))


def ellipse_poly(cx, cy, rx, ry, deg, steps=180):
    a = math.radians(deg)
    pts = []
    for i in range(steps):
        t = 2 * math.pi * i / steps
        x, y = rx * math.cos(t), ry * math.sin(t)
        pts.append(((cx + x * math.cos(a) - y * math.sin(a)) * S, (cy + x * math.sin(a) + y * math.cos(a)) * S))
    return pts


def main():
    a, b = hexrgb("#1a0c08"), hexrgb("#4a1f12")
    small = Image.new("RGBA", (256, 256))
    px = small.load()
    for y in range(256):
        for x in range(256):
            px[x, y] = lerp(a, b, (x + y) / 510) + (255,)
    bg = small.resize((N, N), Image.BILINEAR)
    mask = Image.new("L", (N, N), 0)
    ImageDraw.Draw(mask).rounded_rectangle([32 * S, 32 * S, 992 * S, 992 * S], radius=200 * S, fill=255)
    img = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    img.paste(bg, (0, 0), mask)
    sheen = Image.new("RGBA", (N, N), (0, 0, 0, 0))
    ImageDraw.Draw(sheen).polygon([(76 * S, 120 * S), (512 * S, 80 * S), (948 * S, 120 * S), (948 * S, 300 * S), (512 * S, 265 * S), (76 * S, 300 * S)], fill=(255, 255, 255, 15))
    img = Image.alpha_composite(img, Image.composite(sheen, Image.new("RGBA", (N, N)), mask))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([36 * S, 36 * S, 988 * S, 988 * S], radius=196 * S, outline=hexrgb(GOLD) + (90,), width=8 * S)
    # Beam: gold to ember, drawn as thin vertical slices of a parallelogram.
    x0, x1 = 354, 750
    for x in range(x0 * S, x1 * S):
        t = (x / S - x0) / (x1 - x0)
        top = 300 + (226 - 300) * t
        d.line([(x, top * S), (x, (top + 110) * S)], fill=lerp(hexrgb(GOLD), hexrgb(EMBER), t))
    d.rectangle([354 * S, 330 * S, 406 * S, 730 * S], fill=hexrgb(GOLD))
    d.rectangle([698 * S, 260 * S, 750 * S, 670 * S], fill=hexrgb(EMBER))
    d.polygon(ellipse_poly(318, 740, 112, 84, -22), fill=hexrgb(GOLD))
    d.polygon(ellipse_poly(662, 680, 112, 84, -22), fill=hexrgb(EMBER))
    out = img.resize((1024, 1024), Image.LANCZOS)
    (ROOT / "assets").mkdir(exist_ok=True)
    out.save(ROOT / "assets" / "icon.png")
    (ROOT / "ui" / "public").mkdir(parents=True, exist_ok=True)
    out.resize((256, 256), Image.LANCZOS).save(ROOT / "ui" / "public" / "icon.png")
    print("wrote assets/icon.png and ui/public/icon.png")


if __name__ == "__main__":
    main()
