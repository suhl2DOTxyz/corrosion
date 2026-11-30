#!/usr/bin/env python3
"""Renders the CORROSION app icon: a riveted, rusting steel plate with an
embossed "C". The steel and rust come from a real photograph (ambientCG
Metal041B, CC0); everything else is procedural.

Usage:
    python3 tools/icon/make_icon.py METAL041B_COLOR_JPG [REPO_ROOT]

Writes assets/icon/corrosion-<size>.png (16..512) and assets/icon/corrosion.png (256).
Requires Pillow and NumPy.
"""
import os
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

S = 1024  # working resolution; downsampled at the end
rng = np.random.default_rng(0xC0_2205)


def fbm(size, octaves=6, base=4, seed=0):
    """Tileable-ish fractal value noise in 0..1."""
    r = np.random.default_rng(seed)
    out = np.zeros((size, size))
    amp, total = 1.0, 0.0
    for o in range(octaves):
        cells = base * 2 ** o
        grid = r.random((cells, cells))
        layer = np.asarray(Image.fromarray((grid * 255).astype(np.uint8)).resize((size, size), Image.BICUBIC), dtype=np.float64) / 255.0
        out += layer * amp
        total += amp
        amp *= 0.5
    return out / total


def smoothstep(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def blur(a, r):
    img = Image.fromarray(np.clip(a * 255, 0, 255).astype(np.uint8))
    return np.asarray(img.filter(ImageFilter.GaussianBlur(r)), dtype=np.float64) / 255.0


def mask_from(draw_fn):
    m = Image.new('L', (S, S), 0)
    draw_fn(ImageDraw.Draw(m))
    return np.asarray(m, dtype=np.float64) / 255.0


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    metal_path = sys.argv[1]
    root = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(__file__), '..', '..')
    font_path = os.path.join(root, 'assets', 'fonts', 'BarlowSemiCondensed-Bold.ttf')
    out_dir = os.path.join(root, 'assets', 'icon')
    os.makedirs(out_dir, exist_ok=True)

    photo = np.asarray(Image.open(metal_path).convert('RGB').resize((S, S), Image.LANCZOS), dtype=np.float64) / 255.0
    lum = photo @ np.array([0.299, 0.587, 0.114])

    # Shapes.
    margin, radius = 40, 190
    plate = mask_from(lambda d: d.rounded_rectangle([margin, margin, S - margin, S - margin], radius, fill=255))
    font = ImageFont.truetype(font_path, 820)
    def draw_c(d):
        bbox = d.textbbox((0, 0), 'C', font=font)
        w, h = bbox[2] - bbox[0], bbox[3] - bbox[1]
        d.text(((S - w) / 2 - bbox[0] + 8, (S - h) / 2 - bbox[1] - 6), 'C', font=font, fill=255)
    letter = mask_from(draw_c)
    rivet_pos = [(150, 150), (S - 150, 150), (150, S - 150), (S - 150, S - 150)]
    rivets = mask_from(lambda d: [d.ellipse([x - 34, y - 34, x + 34, y + 34], fill=255) for x, y in rivet_pos])

    # Height field: plate bevel, raised letter, domed rivets, pitting.
    plate_h = blur(plate, 18)
    letter_h = blur(letter, 9)
    yy, xx = np.mgrid[0:S, 0:S]
    dome = np.zeros((S, S))
    for x, y in rivet_pos:
        d = np.sqrt((xx - x) ** 2 + (yy - y) ** 2) / 34.0
        dome = np.maximum(dome, np.sqrt(np.clip(1 - d * d, 0, 1)))
    pits = fbm(S, 7, 8, seed=3)
    height = plate_h * 0.6 + letter_h * 1.0 + dome * 0.7 + (pits - 0.5) * 0.05

    # Rust: grows from plate edges, letter edges, around rivets, in pits, and drips downwards.
    edge_plate = plate * (1 - smoothstep(0.55, 0.95, blur(plate, 40)))
    edge_letter = letter * (1 - smoothstep(0.6, 0.98, blur(letter, 14)))
    halo = np.zeros((S, S))
    for x, y in rivet_pos:
        d = np.sqrt((xx - x) ** 2 + (yy - y) ** 2)
        halo = np.maximum(halo, 1 - smoothstep(30, 95, d))
    drips = np.zeros((S, S))
    for _ in range(70):
        x0 = rng.integers(margin + 30, S - margin - 30)
        y0 = rng.integers(margin + 40, S // 2 + 200)
        length = rng.integers(80, 360)
        width = rng.uniform(2.0, 7.0)
        strength = rng.uniform(0.3, 1.0)
        ys = np.arange(y0, min(S - margin, y0 + length))
        for y in ys:
            t = (y - y0) / length
            xw = x0 + np.sin(y * 0.03 + x0) * 2.0
            lo, hi = int(xw - width * (1 - t * 0.6)), int(xw + width * (1 - t * 0.6)) + 1
            drips[y, max(lo, 0):min(hi, S)] = np.maximum(drips[y, max(lo, 0):min(hi, S)], strength * (1 - t) ** 1.4)
    drips = blur(drips, 2.5)
    for x, y in rivet_pos:
        # Every rivet bleeds a streak.
        cols = slice(x - 12, x + 12)
        for yi in range(y + 25, min(S - margin, y + 300)):
            t = (yi - y - 25) / 275
            drips[yi, cols] = np.maximum(drips[yi, cols], (1 - t) ** 1.2 * 0.9)
    drips = blur(drips, 3)
    noise = fbm(S, 7, 3, seed=11)
    blotch = smoothstep(0.52, 0.72, noise)
    # The photo already has rust patches: find its orange areas and keep them.
    photo_rust = smoothstep(0.03, 0.15, photo[..., 0] - photo[..., 2])
    rust = np.clip(edge_plate * 1.2 + edge_letter * 0.9 + halo * 0.9 + drips * 0.8 + blotch * 0.6 + photo_rust * 0.8
                   + smoothstep(0.62, 0.8, pits) * 0.5, 0, 1)
    # The raised letter faces are scuffed cleaner.
    rust *= 1 - letter * (1 - edge_letter) * 0.55
    rust = smoothstep(0.25, 0.85, rust + (noise - 0.5) * 0.35)

    # Colours: photographic steel, with rust tones graded from its own luminance.
    steel = photo * np.array([0.92, 0.95, 1.0]) * 0.85
    rust_dark = np.array([0.2, 0.08, 0.035])
    rust_mid = np.array([0.47, 0.2, 0.075])
    rust_light = np.array([0.7, 0.37, 0.15])
    grain = fbm(S, 7, 24, seed=31)
    tone = np.clip(lum[..., None] * 1.1 + (noise[..., None] - 0.5) * 0.7 + (grain[..., None] - 0.5) * 0.5 - 0.08, 0, 1)
    rust_col = np.where(tone < 0.5, rust_dark + (rust_mid - rust_dark) * (tone / 0.5), rust_mid + (rust_light - rust_mid) * ((tone - 0.5) / 0.5))
    # Flaking: dark pits inside heavy rust.
    flakes = smoothstep(0.7, 0.85, fbm(S, 6, 16, seed=21)) * rust
    rust_col *= (1 - flakes[..., None] * 0.55)
    albedo = steel * (1 - rust[..., None]) + rust_col * rust[..., None]
    # Letter: darker gunmetal so it reads at small sizes.
    albedo = albedo * (1 - letter[..., None] * 0.25)

    # Lighting from the top-left.
    gy, gx = np.gradient(height * 60.0)
    n = np.stack([-gx, -gy, np.ones_like(height)], -1)
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    light = np.array([-0.55, -0.6, 0.58])
    light /= np.linalg.norm(light)
    diffuse = np.clip(n @ light, 0, 1)
    half = light + np.array([0, 0, 1.0])
    half /= np.linalg.norm(half)
    spec = np.clip(n @ half, 0, 1) ** 40 * (1 - rust) * 0.55
    shade = 0.35 + 0.85 * diffuse
    # Letter casts a soft shadow down-right onto the plate.
    shadow = np.roll(np.roll(blur(letter, 10), 14, 0), 12, 1) * (1 - letter)
    shade *= 1 - shadow * 0.45
    color = albedo * shade[..., None] + spec[..., None]

    # Dark rim around the plate.
    rim = plate * (1 - smoothstep(0.0, 1.0, blur(plate, 4) * 2 - 1))
    color *= (1 - rim[..., None] * 0.7)
    # Grime collects towards the bottom of the plate.
    color *= (1 - smoothstep(0.55, 1.0, yy / S)[..., None] * 0.18)
    rgba = np.dstack([np.clip(color, 0, 1), plate])
    img = Image.fromarray((rgba * 255).round().astype(np.uint8), 'RGBA')

    for size in (512, 256, 128, 64, 48, 32, 16):
        small = img.resize((size, size), Image.LANCZOS)
        if size <= 32:
            small = small.filter(ImageFilter.UnsharpMask(radius=1, percent=60, threshold=0))
        small.save(os.path.join(out_dir, f'corrosion-{size}.png'), optimize=True)
    img.resize((256, 256), Image.LANCZOS).save(os.path.join(out_dir, 'corrosion.png'), optimize=True)
    print('icon written to', out_dir)


if __name__ == '__main__':
    main()
