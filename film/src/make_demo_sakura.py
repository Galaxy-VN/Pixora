"""Sakura Drift — an original procedural demo clip for the Pixora README film.

Everything here is synthesized in Python (NumPy + Pillow): no stock footage,
no photographs and no third-party artwork.  The clip is a spring dusk cherry
tree: a backlit blossom canopy, a warm low sun, and several depth layers of
petals falling through the frame on a shared, gusting wind.

The picture is a real moving clip (60 new frames per second), not a still with
a camera move.  `render_sakura(t)` is deterministic for any clip time t in
seconds and is imported by render_film.py when the README film plays the clip.

Standalone export:
    python film/src/make_demo_sakura.py film/demo/sakura-drift.mp4 --audio
"""
from __future__ import annotations

import argparse
import math
import random
import subprocess
from functools import lru_cache
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

W, H = 1920, 1080
FPS = 60
DUR = 12.0
NF = int(round(DUR * FPS))


def _clamp(x, a=0.0, b=1.0):
    return a if x < a else b if x > b else x


def _smooth(a, b, x):
    t = np.clip((x - a) / (b - a), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def _catmull_closed(points, per=8):
    """Smooth a closed 2-D control polygon with a Catmull-Rom spline."""
    pts = np.asarray(points, dtype=np.float64)
    out = []
    n = len(pts)
    for i in range(n):
        p0, p1, p2, p3 = pts[(i - 1) % n], pts[i], pts[(i + 1) % n], pts[(i + 2) % n]
        for j in range(per):
            t = j / per
            t2, t3 = t * t, t * t * t
            out.append(0.5 * ((2 * p1) + (-p0 + p2) * t + (2 * p0 - 5 * p1 + 4 * p2 - p3) * t2 + (-p0 + 3 * p1 - 3 * p2 + p3) * t3))
    return np.asarray(out)


def _catmull_open(points, per=10):
    pts = np.asarray(points, dtype=np.float64)
    out = []
    n = len(pts)
    for i in range(n - 1):
        p0 = pts[i - 1] if i > 0 else pts[i]
        p1, p2 = pts[i], pts[i + 1]
        p3 = pts[i + 2] if i + 2 < n else pts[i + 1]
        for j in range(per):
            t = j / per
            t2, t3 = t * t, t * t * t
            out.append(0.5 * ((2 * p1) + (-p0 + p2) * t + (2 * p0 - 5 * p1 + 4 * p2 - p3) * t2 + (-p0 + 3 * p1 - 3 * p2 + p3) * t3))
    out.append(pts[-1])
    return np.asarray(out)


# --------------------------------------------------------------------------- #
# Petal shape and palettes
# --------------------------------------------------------------------------- #
# (base colour at the stem, mid colour, tip colour, vein colour)
PETAL_PALETTES = [
    ((226, 94, 140), (255, 170, 200), (255, 242, 247), (255, 230, 238)),
    ((238, 116, 156), (255, 196, 216), (255, 248, 250), (255, 238, 244)),
    ((207, 76, 128), (247, 142, 180), (255, 222, 235), (255, 210, 228)),
    ((242, 132, 134), (255, 195, 174), (255, 244, 224), (255, 236, 210)),
    ((214, 92, 143), (255, 164, 194), (255, 232, 242), (255, 224, 235)),
]

# upright petal: stem at bottom, broad notched tip at top
PETAL_CTRL = [
    (0.00, 1.00), (0.18, 0.91), (0.42, 0.68), (0.64, 0.32), (0.73, -0.08),
    (0.68, -0.47), (0.53, -0.78), (0.33, -0.955), (0.145, -0.985),
    (0.06, -0.94), (0.025, -0.885), (0.0, -0.865),
    (-0.025, -0.885), (-0.06, -0.94), (-0.145, -0.985), (-0.33, -0.955),
    (-0.53, -0.78), (-0.68, -0.47), (-0.73, -0.08), (-0.64, 0.32), (-0.42, 0.68), (-0.18, 0.91),
]


@lru_cache(maxsize=32)
def _petal_rgba(shade: int, size: int = 240, roundness: float = 0.0, alpha: int = 255) -> Image.Image:
    """One high-quality upright petal RGBA on a square canvas (centred)."""
    base, mid, tip, vein = PETAL_PALETTES[shade % len(PETAL_PALETTES)]
    ss = 3
    n = size * ss
    # Fit the petal inside the square with soft padding for rotation.
    half_h = size * 0.455
    half_w = size * 0.405
    ctrl = PETAL_CTRL
    if roundness > 0:
        ctrl = [(x * (1.0 + roundness), y * (1.0 - 0.11 * roundness)) for x, y in ctrl]
    poly = _catmull_closed(ctrl, 10)
    px = (n / 2 + poly[:, 0] * half_w * ss).round().astype(np.int32)
    py = (n / 2 + poly[:, 1] * half_h * ss).round().astype(np.int32)
    mask_im = Image.new("L", (n, n), 0)
    ImageDraw.Draw(mask_im).polygon(list(zip(px.tolist(), py.tolist())), fill=255)
    mask = np.asarray(mask_im, dtype=np.float32) / 255.0
    yy = (np.arange(n, dtype=np.float32)[:, None] / n)
    # 0 at top (tip) .. 1 at bottom (stem)
    base_a, mid_a, tip_a = np.array(base, np.float32), np.array(mid, np.float32), np.array(tip, np.float32)
    col = np.empty((n, n, 3), np.float32)
    # gradient stops: tip 0.0 -> mid 0.42 -> base 1.0
    u = np.clip(yy / 0.42, 0, 1)
    col[:] = tip_a + (mid_a - tip_a) * u
    u2 = np.clip((yy - 0.42) / 0.53, 0, 1)
    col[:] = col * (1 - u2[..., None]) + base_a * u2[..., None]
    # a gentle highlight down the right lobe gives the petal some body
    xx = (np.arange(n, dtype=np.float32)[None, :] / n - 0.5)
    sheen = np.exp(-((xx - 0.17) / 0.17) ** 2 - ((yy - 0.38) / 0.30) ** 2) * 0.10
    col = col + (255.0 - col) * sheen[..., None]
    rgba = np.zeros((n, n, 4), np.uint8)
    rgba[..., :3] = np.clip(col, 0, 255).astype(np.uint8)
    rgba[..., 3] = (mask * alpha).astype(np.uint8)
    im = Image.fromarray(rgba, "RGBA")
    # fine veins, barely there at phone size but they give the big petals texture
    vl = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    vd = ImageDraw.Draw(vl)
    bx, by = n * 0.5, n * 0.84
    for ox, oy, wd, av in [(-0.28, -0.41, 2, 46), (-0.17, -0.52, 2, 32), (0.0, -0.50, 2, 38),
                           (0.20, -0.49, 2, 40), (0.31, -0.38, 2, 30)]:
        vd.line([(bx, by), (n * 0.5 + ox * ss * 25, n * 0.5 + oy * ss * 25)], fill=vein + (av,), width=wd * ss // 2)
    # outline slightly darker than the fill for a crisp edge
    ol = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    od = ImageDraw.Draw(ol)
    od.line(list(zip(px.tolist(), py.tolist())) + [(int(px[0]), int(py[0]))], fill=(190, 78, 122, 90), width=ss)
    im.alpha_composite(vl)
    im.alpha_composite(ol)
    return im.resize((size, size), Image.Resampling.LANCZOS)


@lru_cache(maxsize=512)
def _rotated_petal(shade: int, angle_bucket: int) -> Image.Image:
    base = _petal_rgba(shade)
    return base.rotate(angle_bucket * 6.0, resample=Image.Resampling.BICUBIC)


# --------------------------------------------------------------------------- #
# Flower, bud and canopy
# --------------------------------------------------------------------------- #
FLOWER_SHADES = [
    # petal palette, centre dark, centre ring, stamen, glow tint
    (1, (172, 55, 104), (255, 205, 158), (255, 236, 196)),
    (0, (186, 62, 114), (255, 207, 154), (255, 230, 184)),
    (2, (166, 47, 102), (255, 185, 147), (255, 223, 190)),
    (3, (190, 78, 105), (255, 210, 150), (255, 240, 208)),
    (4, (174, 60, 112), (255, 198, 157), (255, 232, 204)),
]


@lru_cache(maxsize=12)
def _flower_hi(shade: int, n: int = 300) -> Image.Image:
    """High-resolution single cherry blossom, upright (one petal points up)."""
    pal, centre, ring, stamen = FLOWER_SHADES[shade % len(FLOWER_SHADES)]
    petal = _petal_rgba(pal, 240, roundness=0.22).resize((int(n * 0.64), int(n * 0.64)), Image.Resampling.LANCZOS)
    canvas = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    r_shift = n * 0.168
    for k in range(5):
        ang = k * 72.0
        # rotate petal around its own centre, then move it outward along its tip direction
        rp = petal.rotate(ang, resample=Image.Resampling.BICUBIC)
        rad = math.radians(ang)
        dx, dy = math.sin(rad) * r_shift, -math.cos(rad) * r_shift
        px = int(round((n - rp.width) / 2 + dx))
        py = int(round((n - rp.height) / 2 + dy))
        canvas.alpha_composite(rp, (px, py))
    d = ImageDraw.Draw(canvas)
    cr = n * 0.083
    cx = cy = n / 2
    d.ellipse([cx - cr, cy - cr, cx + cr, cy + cr], fill=centre + (245,))
    d.ellipse([cx - cr * 0.58, cy - cr * 0.58, cx + cr * 0.58, cy + cr * 0.58], fill=ring + (220,))
    # a ring of tiny stamens with warm anthers
    rr = random.Random(100 + shade)
    for i in range(18):
        a = i * math.tau / 18 + rr.uniform(-0.12, 0.12)
        r0, r1 = cr * 0.25, cr * rr.uniform(1.3, 1.85)
        x0, y0 = cx + math.cos(a) * r0, cy + math.sin(a) * r0
        x1, y1 = cx + math.cos(a) * r1, cy + math.sin(a) * r1
        d.line([(x0, y0), (x1, y1)], fill=ring + (210,), width=2)
        br = n * rr.uniform(0.011, 0.017)
        d.ellipse([x1 - br, y1 - br, x1 + br, y1 + br], fill=stamen + (245,))
    return canvas


def _branch_polygon(points, widths):
    left, right = [], []
    n = len(points)
    for i, ((x, y), w) in enumerate(zip(points, widths)):
        a = points[max(0, i - 1)]
        b = points[min(n - 1, i + 1)]
        dx, dy = b[0] - a[0], b[1] - a[1]
        ln = math.hypot(dx, dy) or 1.0
        nx, ny = -dy / ln, dx / ln
        left.append((x + nx * w / 2, y + ny * w / 2))
        right.append((x - nx * w / 2, y - ny * w / 2))
    return left + right[::-1]


def _make_twig(x, y, ang, length, width, rng, depth=2, out=None):
    """Recursive fine branching; returns the list of point chains (one per twig)."""
    if out is None:
        out = []
    if depth < 0 or length < 9 or width < 0.6:
        return out
    n = max(4, int(length / 10))
    pts = [(x, y)]
    a = ang
    cur_rot = rng.uniform(-0.03, 0.03)
    for i in range(n):
        cur_rot += rng.uniform(-0.075, 0.075)
        a += cur_rot
        # a slight droop gives the spray weight
        a += 0.035 * math.sin(a)
        x += math.cos(a) * length / n
        y += math.sin(a) * length / n
        pts.append((x, y))
        if depth > 0 and i in (max(1, n // 3), max(2, (2 * n) // 3)) and rng.random() < 0.58:
            side = rng.choice((-1, 1))
            _make_twig(x, y, a + side * rng.uniform(0.38, 0.95), length * rng.uniform(0.42, 0.68),
                       width * rng.uniform(0.48, 0.70), rng, depth - 1, out)
    out.append((pts, width))
    # side twiglets right at the end
    if depth > 0:
        for side in (-1, 1):
            if rng.random() < 0.30:
                _make_twig(x, y, a + side * rng.uniform(0.35, 0.85), length * rng.uniform(0.33, 0.5),
                           width * 0.55, rng, depth - 1, out)
    return out


@lru_cache(maxsize=1)
def _canopy() -> Image.Image:
    """The cherry boughs and blossoms as one transparent RGBA layer."""
    rng = random.Random(2304)
    W2, H2 = W * 2, H * 2
    branches = Image.new("RGBA", (W2, H2), (0, 0, 0, 0))
    bd = ImageDraw.Draw(branches)

    # Hand-placed main boughs: (Catmull control points, width at start, width at end)
    boughs = [
        ([(-90, 338), (80, 270), (255, 262), (430, 224), (590, 185), (760, 175), (925, 192),
          (1075, 157), (1205, 108), (1320, 68), (1430, 50)], 92, 6),
        ([(430, 224), (512, 266), (605, 320), (706, 362), (806, 411), (902, 464), (1004, 474),
          (1105, 448)], 34, 3),
        ([(752, 177), (838, 147), (938, 129), (1032, 111), (1134, 76), (1238, 42)], 29, 3),
        ([(1988, 78), (1830, 102), (1695, 132), (1550, 192), (1460, 250), (1380, 310),
          (1305, 360), (1232, 422)], 58, 3),
        ([(1512, 210), (1470, 272), (1442, 333), (1410, 398), (1367, 454), (1322, 492)], 21, 2),
        ([(-40, 486), (78, 452), (178, 420), (274, 384), (354, 340), (428, 298)], 34, 3),
        ([(925, 190), (982, 245), (1024, 300), (1080, 336), (1146, 354)], 17, 2),
        ([(1695, 132), (1725, 195), (1740, 260), (1710, 320), (1674, 372)], 18, 2),
    ]
    all_twigs = []
    for ctrl, w0, w1 in boughs:
        pts = _catmull_open(ctrl, 24)
        n = len(pts)
        widths = [w1 + (w0 - w1) * ((1 - i / (n - 1)) ** 0.86) for i in range(n)]
        poly = _branch_polygon([tuple(p) for p in pts], widths)
        bd.polygon([(x * 2, y * 2) for x, y in poly], fill=(47, 25, 43, 255))
        # a lit ridge along one edge (light comes from the low sun at right)
        for i in range(0, n - 3, 2):
            x, y = pts[i]; w = widths[i]
            x2, y2 = pts[i + 2]; w2 = widths[i + 2]
            if w < 4:
                continue
            dx, dy = x2 - x, y2 - y; ln = math.hypot(dx, dy) or 1
            nx, ny = dy / ln, -dx / ln  # upward-ish normal
            bd.line([(x * 2 + nx * w * 0.36 * 2, y * 2 + ny * w * 0.36 * 2),
                     (x2 * 2 + nx * w2 * 0.36 * 2, y2 * 2 + ny * w2 * 0.36 * 2)],
                    fill=(116, 55, 78, 115), width=max(2, int(w * 0.10 * 2)))
        # twigs sprout from the boughs
        k = 3
        while k < n - 3:
            x, y = pts[k]; w = widths[k]
            if w < 46 and rng.random() < 0.78:
                tx, ty = pts[k + 1][0] - pts[k - 1][0], pts[k + 1][1] - pts[k - 1][1]
                base_ang = math.atan2(ty, tx)
                side = rng.choice((-1, 1))
                ang = base_ang + side * rng.uniform(0.42, 1.12)
                if w > 20 and rng.random() < 0.55:
                    ang = base_ang + rng.uniform(-0.55, 0.55)
                tw = _make_twig(x, y, ang, rng.uniform(66, 168) * (0.68 + 0.34 * min(1, w / 30)),
                                max(1.5, w * rng.uniform(0.18, 0.29)), rng,
                                depth=2 if w < 30 and rng.random() < 0.34 else 1)
                all_twigs += tw
            k += rng.choice((5, 6, 7)) if w > 30 else rng.choice((6, 7, 8))
    # draw twigs: thickest first
    all_twigs.sort(key=lambda p: -p[1])
    for pts, width in all_twigs:
        xs = [p[0] * 2 for p in pts]; ys = [p[1] * 2 for p in pts]
        w2 = max(2, int(width * 1.65))
        bd.line(list(zip(xs, ys)), fill=(52, 27, 45, 255), width=w2, joint="curve")
        # tiny warm highlight on twigs facing the sun
        if width > 1.6:
            bd.line(list(zip([x + 1 for x in xs], [y - 1 for y in ys])), fill=(122, 59, 84, 92), width=max(1, w2 // 3))
    branches = branches.resize((W, H), Image.Resampling.LANCZOS)

    # ---- blossom anchors: along every twig, denser toward the tips ----
    anchors = []  # (x, y, base radius, palette bias, group weight)
    for pts, width in all_twigs:
        if len(pts) < 3:
            continue
        # a spray of bloom sits near the tip and at one fork, not along the whole twig
        seg_n = len(pts)
        idxs = [int(seg_n * rng.uniform(0.58, 0.78)), seg_n - 1]
        for j, idx in enumerate(idxs):
            x, y = pts[min(idx, seg_n - 1)]
            if rng.random() < 0.20 and j != len(idxs) - 1:
                continue
            nn = rng.choice((1, 1, 2, 2, 3))
            for _ in range(nn):
                ox, oy = rng.gauss(0, 1), rng.gauss(0, 1)
                anchors.append((x + ox * rng.uniform(9, 23), y + oy * rng.uniform(8, 20),
                                rng.uniform(18, 28) + rng.uniform(0, 5), 0))
    # clouds of blooms around heavier forks / along main boughs, as on a real cherry tree
    for ctrl, w0, w1 in boughs:
        pts = _catmull_open(ctrl, 24)
        n = len(pts)
        for i in range(6, n - 3, 12):
            x, y = pts[i]; w = w1 + (w0 - w1) * ((1 - i / (n - 1)) ** 0.86)
            if w > 52 or rng.random() < 0.22:
                continue
            if rng.random() < 0.62:
                for _ in range(rng.choice((1, 2))):
                    anchors.append((x + rng.uniform(-26, 26), y + rng.uniform(-30, 16),
                                    rng.uniform(18, 29), 0))

    # The canopy is airy: a bounded number of blooms lets sky and boughs stay visible.
    rng.shuffle(anchors)
    anchors = anchors[:430]
    layers = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    # soft pooled shadow inside each cluster makes the mass feel voluminous
    shadow = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    sd = ImageDraw.Draw(shadow)
    for x, y, rad, _ in anchors:
        sd.ellipse([x - rad * 1.04, y - rad * 0.90 + 8, x + rad * 1.04, y + rad * 0.90 + 8], fill=(104, 31, 74, 38))
    shadow = shadow.filter(ImageFilter.GaussianBlur(15))
    layers.alpha_composite(shadow)

    flower_cache = {}
    # a few deeper-pink buds poking out between the flowers
    for _ in range(60):
        x, y, rad, _ = rng.choice(anchors)
        bx, by = x + rng.uniform(-26, 26), y + rng.uniform(-24, 24)
        br = rng.uniform(6, 11)
        tilt = rng.uniform(-0.8, 0.8)
        for l in range(3):
            ex = bx + math.cos(tilt + l * 2.1) * br * 0.7
            ey = by + math.sin(tilt + l * 2.1) * br * 0.7
            ImageDraw.Draw(layers).ellipse([ex - br, ey - br * 1.3, ex + br, ey + br * 1.3], fill=(228, 105, 151, 220))
            ImageDraw.Draw(layers).ellipse([ex - br * 0.6, ey - br * 0.8, ex + br * 0.2, ey + br * 0.1], fill=(255, 194, 214, 165))

    for x, y, rad, _ in anchors:
        if not (-40 < x < W + 40 and -40 < y < H + 40):
            continue
        # palette drifts warmer on the sun side, cooler in the upper-left shade
        sun_catch = _clamp((x - 700) / 800.0) * 0.6 + _clamp((y - 160) / 500.0) * 0.2
        if rng.random() < 0.22 + sun_catch * 0.25:
            shade = rng.choice((3, 3, 0, 1))
        elif rng.random() < 0.25:
            shade = 2
        else:
            shade = rng.choice((0, 1, 4, 1))
        size = int(round(rad * 2 * rng.uniform(1.04, 1.42)))
        size = max(34, min(84, size))
        ang = rng.choice((0, 1, 2, 3, 4)) * 14.4 + rng.uniform(-7, 7)
        key = (shade, size, int(round(ang)))
        if key not in flower_cache:
            hi = _flower_hi(shade)
            rot = hi.rotate(ang, resample=Image.Resampling.BICUBIC, expand=True)
            # rotate with expand changes bbox; centre crop/resize to target square
            side = min(rot.size)
            rot = rot.crop(((rot.width - side) // 2, (rot.height - side) // 2,
                            (rot.width + side) // 2, (rot.height + side) // 2))
            flower_cache[key] = rot.resize((size, size), Image.Resampling.LANCZOS)
        sp = flower_cache[key]
        ox = int(round(x + rng.gauss(0, 10) - size / 2))
        oy = int(round(y + rng.gauss(0, 9) - size / 2))
        layers.alpha_composite(sp, (ox, oy))

    # unify: softly luminous edge toward sun, gentle clarity pass
    out = branches.copy()
    out.alpha_composite(layers)
    return out


# --------------------------------------------------------------------------- #
# Sky background
# --------------------------------------------------------------------------- #
@lru_cache(maxsize=1)
def _background() -> Image.Image:
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    y = yy / (H - 1)
    x = xx / (W - 1)
    stops = [0.0, 0.16, 0.34, 0.50, 0.61, 0.70, 0.78, 1.0]
    cols = [(19, 17, 48), (35, 27, 75), (73, 40, 96), (127, 57, 102),
            (201, 85, 105), (241, 131, 116), (255, 177, 133), (244, 170, 140)]
    arr = np.zeros((H, W, 3), np.float32)
    for c in range(3):
        arr[..., c] = np.interp(y, stops, [v[c] for v in cols])
    arr = arr.astype(np.float32)

    # low spring sun, slightly right of centre
    sx, sy = 1392.0, 654.0
    dx, dy = xx - sx, (yy - sy) * 0.94
    r = np.sqrt(dx * dx + dy * dy)
    halo1 = np.exp(-(r / 95.0) ** 2) * 0.95
    halo2 = np.exp(-(r / 250.0) ** 2) * 0.62
    halo3 = np.exp(-(r / 610.0) ** 2) * 0.30
    glow = np.clip(halo1 + halo2 + halo3, 0, 1.25)
    sun_col = np.array([255, 199, 142], np.float32)
    # additive warm light clipped softly
    arr = arr + glow[..., None] * sun_col * 0.56
    core = 1.0 - _smooth(45.0, 62.0, r)
    disc_col = np.array([255, 238, 205], np.float32)
    arr = arr * (1 - core[..., None]) + disc_col * core[..., None]
    arr = np.clip(arr, 0, 255)

    # wispy high clouds; the sun is just above the horizon haze
    rng = np.random.default_rng(47)
    def _cloud(seed, shape, blur):
        rr = np.random.default_rng(seed)
        a = (rr.random(shape) * 255).astype(np.uint8)
        im = Image.fromarray(a, "L").resize((W, H), Image.Resampling.BICUBIC).filter(ImageFilter.GaussianBlur(blur))
        return np.asarray(im, np.float32) / 255.0
    n1 = _cloud(11, (24, 36), 26)
    n2 = _cloud(23, (55, 50), 11)
    cloud = np.clip((n1 * 0.72 + n2 * 0.28 - 0.46) * 2.9, 0, 1)
    band = np.exp(-((y - 0.48) / 0.15) ** 2) * 0.52 + np.exp(-((y - 0.30) / 0.11) ** 2) * 0.26
    # keep the sun core open
    open_sun = 1.0 - np.exp(-(r / 210.0) ** 2) * 0.55
    ca = np.clip(cloud * band * open_sun, 0, 0.62)
    # warm underside near the sun, cool lilac above
    warmth = np.exp(-((xx - sx) / 760.0) ** 2 - ((yy - sy) / 340.0) ** 2)
    c_col_top = np.array([120, 78, 130], np.float32)
    c_col_warm = np.array([255, 186, 164], np.float32)
    ccol = c_col_top * (1 - warmth[..., None] * 0.8) + c_col_warm * (warmth[..., None] * 0.8)
    arr = arr * (1 - ca[..., None]) + ccol * ca[..., None]

    # thin lavender cirrus streaks high up
    streaks = _cloud(71, (8, 90), 9)
    sa = np.clip((streaks - 0.53) * 2.4, 0, 1) * np.exp(-((y - 0.20) / 0.10) ** 2) * 0.22
    arr = arr * (1 - sa[..., None]) + np.array([158, 114, 171], np.float32) * sa[..., None]

    # three layers of distant hills, each cooler and darker near the viewer
    xpix = np.arange(W, dtype=np.float32)
    far_y = 782 + 36 * np.sin(xpix * 0.0027 + 0.6) + 22 * np.sin(xpix * 0.0071 + 1.4) + 13 * np.sin(xpix * 0.016 + 0.2)
    mid_y = 876 + 50 * np.sin(xpix * 0.0035 + 2.0) + 24 * np.sin(xpix * 0.0083 + 0.1) + 10 * np.sin(xpix * 0.021)
    near_y = 975 + 46 * np.sin(xpix * 0.0022 + 4.2) + 22 * np.sin(xpix * 0.0058 + 0.8) + 8 * np.sin(xpix * 0.019 + 1.0)
    for yr, col_top, col_bot, haze in [
        (far_y, (116, 68, 112), (87, 54, 98), 0.32),
        (mid_y, (69, 43, 88), (47, 33, 70), 0.20),
        (near_y, (35, 25, 57), (20, 17, 37), 0.08),
    ]:
        mask = _smooth(-1.2, 1.2, yy - yr[None, :].astype(np.float32))
        depth = np.clip((yy - yr[None, :].astype(np.float32)) / 190.0, 0, 1)
        col = np.array(col_top, np.float32)[None, None, :] * (1 - depth[..., None]) + np.array(col_bot, np.float32)[None, None, :] * depth[..., None]
        # sun-side rim is warmed by the low light
        catch = np.exp(-((xx - sx) / 460.0) ** 2) * (1 - depth) * haze
        col = col + catch[..., None] * np.array([255, 142, 120], np.float32) * 0.63
        arr = arr * (1 - mask[..., None]) + col * mask[..., None]
        # faint luminous mist line along the crest
        crest = np.exp(-((yy - yr[None, :].astype(np.float32)) / 3.0) ** 2) * haze * 0.9
        arr = arr + crest[..., None] * np.array([255, 154, 142], np.float32) * 0.21
    arr = np.clip(arr, 0, 255)

    # far-bank cherry groves: soft rose cloudlets along the valley
    groves = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    gd = ImageDraw.Draw(groves)
    rr = random.Random(816)
    for _ in range(130):
        gx = rr.uniform(-40, W + 40)
        gy = 790 + 36 * math.sin(gx * 0.0027 + 0.6) + 22 * math.sin(gx * 0.0071 + 1.4) + rr.uniform(-12, 16)
        gr = rr.uniform(10, 36)
        gd.ellipse([gx - gr, gy - gr * 0.80, gx + gr, gy + gr * 0.64],
                   fill=(rr.randint(202, 244), rr.randint(118, 156), rr.randint(143, 176), rr.randint(52, 102)))
    groves = groves.filter(ImageFilter.GaussianBlur(6.5))

    # very subtle paper/grain so gradients do not band after H.264
    rng2 = np.random.default_rng(912)
    grain = rng2.normal(0.0, 1.15, (H, W, 1)).astype(np.float32)
    out = Image.fromarray(np.clip(arr + grain, 0, 255).astype(np.uint8), "RGB").convert("RGBA")
    out.alpha_composite(groves)
    return out.convert("RGB")


# --------------------------------------------------------------------------- #
# Petal field
# --------------------------------------------------------------------------- #
class _Petal:
    __slots__ = ("x0", "y0", "length", "vy", "vx", "amp", "amp2", "w", "ph", "rot0", "spin",
                 "shade", "squash_ph", "squash_w", "squash_lo", "blur", "mx", "my", "alpha")

    def __init__(self, rng, x0, y0, length, vy, vx, amp, amp2, w, rot0, spin, shade,
                 squash_ph, squash_w, squash_lo, blur, margin_x, margin_y, alpha=1.0):
        self.x0, self.y0 = x0, y0
        self.length = length
        self.vy, self.vx = vy, vx
        self.amp, self.amp2, self.w, self.ph = amp, amp2, w, rng.uniform(0, math.tau)
        self.rot0, self.spin = rot0, spin
        self.shade = shade
        self.squash_ph, self.squash_w, self.squash_lo = squash_ph, squash_w, squash_lo
        self.blur, self.mx, self.my, self.alpha = blur, margin_x, margin_y, alpha


@lru_cache(maxsize=1)
def _petal_layers():
    rng = random.Random(5107)
    layers = []
    specs = [
        # name, count, len range, vy range, vx range, amp range, spiral freq range, spin range (deg/s), blur range
        ("back", 135, (7, 17), (25, 55), (-16, -4), (8, 24), (0.35, 0.8), (-55, -18), (0.25, 0.9)),
        ("mid", 125, (18, 36), (82, 138), (-38, -12), (18, 50), (0.42, 1.0), (-105, 45), (0.0, 0.0)),
        ("front", 30, (38, 74), (138, 205), (-70, -25), (32, 76), (0.42, 1.05), (-115, 85), (0.9, 2.0)),
        ("near", 9, (92, 176), (182, 268), (-108, -42), (48, 126), (0.38, 0.92), (-85, 75), (2.8, 6.2)),
    ]
    for name, count, lrange, vyr, vxr, ampr, wr, spinr, blurr in specs:
        arr = []
        for i in range(count):
            margin_x = (lrange[1] + ampr[1]) * 1.05 + 24
            margin_y = lrange[1] * 0.7 + 60
            # distribute sizes with a bias toward the small end, so a few large petals remain accents
            q = rng.random()
            if name in ("back", "mid"):
                length = lrange[0] + (lrange[1] - lrange[0]) * (q ** 1.45)
            else:
                length = lrange[0] + (lrange[1] - lrange[0]) * q
            # warm palette is more likely for petals drifting through the sun side
            rsh = rng.random()
            shade = 3 if rsh < 0.22 else (2 if rsh < 0.36 else (0 if rsh < 0.58 else (4 if rsh < 0.78 else 1)))
            if name == "back":
                # far petals are paler and lower contrast
                shade = 1 if rsh < 0.55 else (4 if rsh < 0.8 else 0)
            p = _Petal(
                rng,
                x0=rng.uniform(-margin_x, W + margin_x),
                y0=rng.uniform(-margin_y, H + margin_y),
                length=length,
                vy=rng.uniform(*vyr), vx=rng.uniform(*vxr),
                amp=rng.uniform(*ampr), amp2=rng.uniform(*ampr) * rng.uniform(0.18, 0.45),
                w=rng.uniform(*wr),
                rot0=rng.uniform(0, 360), spin=rng.uniform(*spinr),
                shade=shade,
                squash_ph=rng.uniform(0, math.tau), squash_w=rng.uniform(*wr) * rng.uniform(1.5, 2.6),
                squash_lo=rng.uniform(0.34, 0.52) if name != "back" else rng.uniform(0.58, 0.78),
                blur=rng.uniform(*blurr),
                margin_x=margin_x, margin_y=margin_y,
                alpha=rng.uniform(0.5, 0.88) if name == "back" else (rng.uniform(0.60, 0.86) if name == "near" else 1.0),
            )
            arr.append(p)
        layers.append((name, arr))
    return layers


def _wind_gust(t):
    """A shared slow swell, so some moments breathe with more petals crossing."""
    return 0.5 + 0.5 * math.sin(t * 0.62 - 0.9)


def _draw_petals(canvas, t, layer_name):
    layers = _petal_layers()
    arr = next(a for n, a in layers if n == layer_name)
    gust = _wind_gust(t)
    for p in arr:
        w, m = W, H
        sway = p.amp * math.sin(p.w * t + p.ph) + p.amp2 * math.sin(2.1 * p.w * t + p.ph * 1.7)
        # wind blows softly left/down; the periodic term makes coherent drifts
        x = p.x0 + p.vx * t * (0.80 + 0.32 * gust) + sway + 20 * math.sin(0.31 * t + p.y0 * 0.004)
        x = ((x + p.mx) % (W + 2 * p.mx)) - p.mx
        y = p.y0 + p.vy * t * (0.88 + 0.24 * gust) + (p.length * 0.33) * math.sin(0.9 * p.w * t + p.squash_ph)
        y = ((y + p.my) % (H + 2 * p.my)) - p.my
        angle = p.rot0 + p.spin * t
        squash = p.squash_lo + (1.0 - p.squash_lo) * abs(math.cos(p.squash_w * t + p.squash_ph))
        rot = _rotated_petal(p.shade, int(round(angle / 6.0)) % 60)
        factor = p.length / 200.0
        rw = max(2, int(round(240 * factor * squash)))
        rh = max(2, int(round(240 * factor)))
        # sub-pixel positioning: integer centre is fine at these sizes; hero petals use round()
        x0 = int(round(x - rw / 2)); y0 = int(round(y - rh / 2))
        if x0 > W or y0 > H or x0 + rw < 0 or y0 + rh < 0:
            continue
        lq = Image.Resampling.LANCZOS if p.length < 80 else Image.Resampling.BILINEAR
        sp = rot.resize((rw, rh), lq)
        if p.blur > 0.05:
            sp = sp.filter(ImageFilter.GaussianBlur(p.blur))
        canvas.paste(sp, (x0, y0), sp)


@lru_cache(maxsize=8)
def render_sakura(t_round: float) -> Image.Image:
    """Render the Sakura Drift clip at time t (seconds, rounded to 1/600 s)."""
    t = float(t_round)
    base = _background().copy()
    _draw_petals(base, t, "back")
    base.paste(_canopy(), (0, 0), _canopy())
    _draw_petals(base, t, "mid")
    _draw_petals(base, t, "front")
    _draw_petals(base, t, "near")
    return base


def render_at(t: float) -> Image.Image:
    """Public entry: deterministic frame for clip-local time t (seconds)."""
    t = t % DUR
    return render_sakura(round(t * 600.0) / 600.0).copy()


# --------------------------------------------------------------------------- #
# Standalone export + synthesized breeze (no samples)
# --------------------------------------------------------------------------- #
def make_ambience(path: Path, dur: float = DUR, sr: int = 48000):
    """A gentle original spring breeze with sparse glassy chimes; no samples."""
    rng = np.random.default_rng(2026)
    n = int(round(dur * sr))
    tt = np.arange(n, dtype=np.float32) / sr
    # filtered noise: airy pink-ish breeze with slow swells
    noise = rng.normal(0, 1, n).astype(np.float32)
    # one-pole smoothing for the soft hiss, plus high-passed air
    spec = np.fft.rfft(noise)
    freqs = np.fft.rfftfreq(n, 1 / sr)
    shaping = (freqs / 500.0).clip(0.0, 1.0) ** 0.5 / np.sqrt(np.maximum(1.0, freqs / 2500.0) ** 2 + 1)
    wind = np.fft.irfft(spec * shaping, n).astype(np.float32)
    wind /= np.max(np.abs(wind)) + 1e-6
    gust = 0.23 + 0.17 * np.sin(math.tau * 0.075 * tt - 0.3) + 0.08 * np.sin(math.tau * 0.19 * tt + 0.8)
    left = wind * gust
    right = np.roll(wind, 211) * gust * 0.93
    mix = np.stack([left, right], axis=1).astype(np.float32)
    # sparse original soft chimes, pentatonic D major, panned
    def note(t0, hz, amp, pan, decay=1.6):
        i0 = int(t0 * sr)
        seg = int(min(decay * 3.2, dur - t0) * sr)
        if seg <= 0:
            return
        ts = np.arange(seg, dtype=np.float32) / sr
        env = np.minimum(ts / 0.012, 1.0) * np.exp(-ts / decay)
        sig = np.sin(math.tau * hz * ts) + 0.36 * np.sin(math.tau * hz * 2.01 * ts) * np.exp(-ts / 0.5) + 0.14 * np.sin(math.tau * hz * 3.03 * ts) * np.exp(-ts / 0.22)
        sig = sig * env * amp
        gl, gr = math.cos((pan + 1) * math.pi / 4), math.sin((pan + 1) * math.pi / 4)
        mix[i0:i0 + seg, 0] += sig * gl
        mix[i0:i0 + seg, 1] += sig * gr
    for t0, midi, amp, pan in [(0.42, 86, .046, -.25), (1.70, 81, .034, .3), (3.05, 88, .031, .1),
                                (4.36, 90, .039, -.35), (5.58, 86, .030, .32), (6.84, 93, .036, -.1),
                                (7.82, 88, .032, .22), (8.93, 86, .028, -.32), (10.24, 81, .040, .12)]:
        note(t0, 440 * 2 ** ((midi - 69) / 12), amp, pan)
    # gentle 8ms fade-in / 700ms fade-out
    fi = int(0.008 * sr); fo = int(0.70 * sr)
    mix[:fi] *= np.linspace(0, 1, fi, dtype=np.float32)[:, None]
    mix[-fo:] *= np.linspace(1, 0, fo, dtype=np.float32)[:, None]
    rms = float(np.sqrt(np.mean(mix.astype(np.float64) ** 2)))
    mix *= 0.05 / max(rms, 1e-6)   # quiet ambience; final peak guard below
    peak = float(np.max(np.abs(mix)))
    if peak > 0.12:
        mix *= 0.12 / peak
    pcm = (np.clip(mix, -1, 1) * 32767.0).astype("<i2")
    import wave
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(2); wf.setsampwidth(2); wf.setframerate(sr); wf.writeframes(pcm.tobytes())


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out", help="output MP4")
    ap.add_argument("--stills", default="", help="comma-separated clip times; write PNGs to --outdir instead")
    ap.add_argument("--outdir", default="film/work/sakura_stills")
    ap.add_argument("--start", type=float, default=0.0)
    ap.add_argument("--end", type=float, default=DUR)
    ap.add_argument("--audio", action="store_true", help="mux synthesized breeze + chimes")
    ap.add_argument("--sheet", default="")
    args = ap.parse_args()
    if args.stills:
        outdir = Path(args.outdir); outdir.mkdir(parents=True, exist_ok=True)
        times = [float(x) for x in args.stills.split(",") if x.strip()]
        for tt in times:
            im = render_at(tt)
            im.save(outdir / f"sakura_{tt:05.2f}.png")
        return
    out = Path(args.out)
    out.parent.mkdir(parents=True, exist_ok=True)
    f0, f1 = int(round(args.start * FPS)), int(round(args.end * FPS))
    cmd = ["ffmpeg", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-",
           "-vf", "scale=out_color_matrix=bt709:out_range=tv,setsar=1,format=yuv420p",
           "-c:v", "libx264", "-preset", "medium", "-crf", "16", "-profile:v", "high",
           "-x264-params", "colorprim=bt709:transfer=bt709:colormatrix=bt709",
           "-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
           "-movflags", "+faststart", str(out if not args.audio else out.with_suffix(".video.mp4"))]
    proc = subprocess.Popen(cmd, stdin=subprocess.PIPE)
    import time
    t0 = time.time()
    for n in range(f0, f1):
        im = render_at(n / FPS)
        proc.stdin.write(im.tobytes())
        if n % 60 == 0:
            print(f"sakura frame {n}/{f1} {time.time()-t0:.1f}s", flush=True)
    proc.stdin.close()
    rc = proc.wait()
    if rc != 0:
        raise SystemExit(rc)
    if args.audio:
        wav = out.with_suffix(".ambience.wav")
        make_ambience(wav, (f1 - f0) / FPS)
        subprocess.run(["ffmpeg", "-y", "-i", str(out.with_suffix(".video.mp4")), "-i", str(wav),
                        "-c:v", "copy", "-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-shortest",
                        "-movflags", "+faststart", str(out)], check=True)
        out.with_suffix(".video.mp4").unlink(missing_ok=True)
        wav.unlink(missing_ok=True)
    print("wrote", out, flush=True)


if __name__ == "__main__":
    main()
