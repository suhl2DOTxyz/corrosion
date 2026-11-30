#!/usr/bin/env python3
"""Rebuilds CORROSION's texture assets from ambientCG (CC0) downloads.

Usage:
    python3 tools/textures/build_textures.py SRC_DIR [REPO_ROOT]

SRC_DIR holds the extracted `*_1K-JPG_Color.jpg` and `*_1K-JPG_NormalGL.jpg`
files of the materials listed below (download the "1K-JPG" zips from
https://ambientcg.com/view?id=<ID>). Requires Pillow and NumPy.

Outputs:
  assets/textures/terrain/<layer>_color.jpg   photographic colour, 1024²
  assets/textures/terrain/<layer>_normal.jpg  OpenGL normal map, 512²
  assets/textures/surfaces/<name>_detail.jpg  object detail map, 512², mean
                                              linear value 0.3 (the shader
                                              divides by 0.3 and multiplies
                                              by the vertex colour)
  assets/textures/surfaces/<name>_normal.jpg  OpenGL normal map, 512²
The fur ("hide") maps are procedurally generated (original work).
"""
import os
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

# Terrain layers: (layer, ambientCG id, brightness, desaturation, rgb multiplier).
TERRAIN = [
    ('grass', 'Grass004', 0.82, 0.0, (0.95, 1.0, 1.0)),
    ('forest', 'ScatteredLeaves009', 0.5, 0.25, (1.0, 1.06, 1.0)),
    ('sand', 'Ground080', 1.0, 0.0, (1.0, 1.0, 1.0)),
    ('rock', 'Rock030', 1.0, 0.0, (1.0, 1.0, 1.0)),
    ('snow', 'Snow006', 1.0, 0.0, (1.0, 1.0, 1.0)),
    ('mud', 'Ground071', 0.5, 0.2, (0.95, 1.0, 0.95)),
]
# Object surfaces: (name, ambientCG id, luminance contrast, chroma kept).
SURFACES = [
    ('bark', 'Bark014', 1.0, 0.6),
    ('wood', 'Wood062', 1.1, 0.4),
    ('stone', 'Rock030', 0.9, 0.5),
    ('metal', 'Metal041B', 0.8, 0.8),
    ('foliage', 'ScatteredLeaves008', 0.9, 0.25),
    ('cloth', 'Fabric086', 1.4, 0.0),
]
LUMA = np.array([0.2126, 0.7152, 0.0722])


def to_lin(x):
    x = x / 255.0
    return np.where(x <= 0.04045, x / 12.92, ((x + 0.055) / 1.055) ** 2.4)


def to_srgb8(x):
    x = np.clip(x, 0, 1)
    s = np.where(x <= 0.0031308, x * 12.92, 1.055 * x ** (1 / 2.4) - 0.055)
    return (s * 255.0).round().astype(np.uint8)


def load(path, size):
    return Image.open(path).convert('RGB').resize((size, size), Image.LANCZOS)


def terrain(src, out):
    for layer, acg, k, desat, mul in TERRAIN:
        lin = to_lin(np.asarray(load(f'{src}/{acg}_1K-JPG_Color.jpg', 1024), dtype=np.float64)) * k
        lum = (lin @ LUMA)[..., None]
        lin = (lin * (1 - desat) + lum * desat) * np.array(mul)
        Image.fromarray(to_srgb8(lin)).save(f'{out}/{layer}_color.jpg', quality=85, optimize=True)
        load(f'{src}/{acg}_1K-JPG_NormalGL.jpg', 512).save(f'{out}/{layer}_normal.jpg', quality=90, optimize=True)
        print(f'terrain {layer} <- {acg}')


def surfaces(src, out):
    for name, acg, k, s in SURFACES:
        lin = to_lin(np.asarray(load(f'{src}/{acg}_1K-JPG_Color.jpg', 512), dtype=np.float64))
        lum = lin @ LUMA
        mean_c = lin.reshape(-1, 3).mean(axis=0)
        mean_l = lum.mean()
        rel = 1.0 + k * (lum / mean_l - 1.0)
        chroma = np.clip((lin / np.maximum(lum, 1e-4)[..., None]) / (mean_c / mean_l), 0.5, 2.0)
        detail = 0.3 * rel[..., None] * (1.0 + s * (chroma - 1.0))
        Image.fromarray(to_srgb8(detail)).save(f'{out}/{name}_detail.jpg', quality=88, optimize=True)
        load(f'{src}/{acg}_1K-JPG_NormalGL.jpg', 512).save(f'{out}/{name}_normal.jpg', quality=90, optimize=True)
        print(f'surface {name} <- {acg}')


def fur(out, n=512):
    """Tileable fur: strands along the image's vertical axis (texture V)."""
    rng = np.random.default_rng(0xF0F0)
    height = Image.new('L', (n, n), 128)
    d = ImageDraw.Draw(height)
    for _ in range(9000):
        x, y = rng.uniform(0, n, 2)
        ang = np.pi / 2 + rng.normal(0, 0.22)
        length = rng.uniform(8, 26)
        dx, dy = np.cos(ang) * length, np.sin(ang) * length
        v = int(float(np.clip(rng.normal(0.5, 0.22), 0.05, 1.0)) * 255)
        w = int(rng.choice([1, 1, 2]))
        for ox in (-n, 0, n):
            for oy in (-n, 0, n):
                d.line([(x + ox, y + oy), (x + dx + ox, y + dy + oy)], fill=v, width=w)
    h = np.asarray(height.filter(ImageFilter.GaussianBlur(0.7)), dtype=np.float64) / 255.0
    clump = Image.fromarray((rng.random((16, 16)) * 255).astype(np.uint8)).resize((n, n), Image.BICUBIC)
    clump = np.asarray(clump, dtype=np.float64) / 255.0
    lum = np.maximum(1.0 + 0.5 * (h - h.mean()) / h.std(), 0.15) * (0.85 + 0.3 * clump)
    lum = 0.3 * lum / lum.mean()
    g = to_srgb8(lum)
    Image.fromarray(np.stack([g, g, g], -1)).save(f'{out}/hide_detail.jpg', quality=88, optimize=True)
    s = 2.5
    dhdx = (np.roll(h, -1, 1) - np.roll(h, 1, 1)) * 0.5
    dhdrow = (np.roll(h, -1, 0) - np.roll(h, 1, 0)) * 0.5
    nrm = np.stack([-dhdx * s, dhdrow * s, np.ones_like(h)], -1)
    nrm /= np.linalg.norm(nrm, axis=-1, keepdims=True)
    Image.fromarray(((nrm * 0.5 + 0.5) * 255).round().astype(np.uint8)).save(f'{out}/hide_normal.jpg', quality=90, optimize=True)
    print('surface hide <- procedural fur')


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    src = sys.argv[1]
    root = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(__file__), '..', '..')
    t_out = os.path.join(root, 'assets', 'textures', 'terrain')
    s_out = os.path.join(root, 'assets', 'textures', 'surfaces')
    os.makedirs(t_out, exist_ok=True)
    os.makedirs(s_out, exist_ok=True)
    terrain(src, t_out)
    surfaces(src, s_out)
    fur(s_out)


if __name__ == '__main__':
    main()
