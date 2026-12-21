"""Generate original procedural demo photos used for Pixora captures. No third-party imagery."""
import numpy as np
from PIL import Image, ImageDraw, ImageFilter
from pathlib import Path
import sys

OUT = Path(sys.argv[1] if len(sys.argv) > 1 else "film/work/photos")
OUT.mkdir(parents=True, exist_ok=True)
rng = np.random.default_rng(41)
W, H = 1800, 1200

def vgrad(stops, h=H, w=W):
    ys = np.linspace(0, 1, h)
    cols = []
    for k in range(3):
        cols.append(np.interp(ys, [s[0] for s in stops], [s[1][k] for s in stops]))
    arr = np.stack(cols, axis=1)[:, None, :] * np.ones((1, w, 1))
    return arr.astype(np.float32)

def save(arr, name, blur=0.0):
    img = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8), "RGB")
    if blur:
        img = img.filter(ImageFilter.GaussianBlur(blur))
    img.save(OUT / name, quality=92)
    print("wrote", name)

def noise_field(h, w, scale, seed):
    r = np.random.default_rng(seed)
    small = r.random((max(2, h // scale), max(2, w // scale))).astype(np.float32)
    im = Image.fromarray((small * 255).astype(np.uint8)).resize((w, h), Image.BICUBIC)
    return np.asarray(im, dtype=np.float32) / 255.0

def ridge(h, w, base, amp, seed, octaves=4):
    x = np.linspace(0, 1, w)
    y = np.full(w, base, dtype=np.float32)
    for o in range(octaves):
        r = np.random.default_rng(seed + o)
        k = 2 ** (o + 1)
        ph = r.random() * 6.28
        y += amp / (o + 1) * np.sin(x * k * np.pi + ph) * r.uniform(.5, 1)
    return y

def over_mountains(arr, ridge_y, color, feather=2):
    h, w, _ = arr.shape
    yy = np.arange(h)[:, None]
    m = np.clip((yy - ridge_y[None, :]) / feather + .5, 0, 1)[..., None]
    return arr * (1 - m) + np.array(color, np.float32) * m

def sun(arr, cx, cy, r, color, glow=0.35):
    h, w, _ = arr.shape
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    d = np.hypot(xx - cx, yy - cy)
    halo = np.exp(-(d / (r * 6)) ** 2)[..., None] * glow
    disc = np.clip((r - d) / 2.0, 0, 1)[..., None]
    arr = arr + halo * np.array(color, np.float32) * 0.6
    return arr * (1 - disc) + np.array(color, np.float32) * disc

def grain(arr, amt=6):
    return arr + (rng.random((arr.shape[0], arr.shape[1], 1)) - .5) * amt

# 1 Alpine sunrise
a = vgrad([(0, (26, 38, 72)), (.38, (240, 138, 86)), (.62, (255, 196, 128)), (1, (70, 92, 128))])
a = sun(a, 1180, 650, 64, (255, 236, 190), .5)
for i, (base, amp, col, seed) in enumerate([(600, 60, (96, 92, 124), 3), (680, 50, (64, 68, 98), 9), (770, 42, (40, 46, 72), 14), (860, 25, (24, 28, 46), 22)]):
    a = over_mountains(a, ridge(H, W, base + i * 30, amp, seed), col)
a = a.copy(); a[960:, :, :] = a[960:, :, :] * .55 + np.array([36, 46, 74], np.float32) * .45
save(grain(a), "Alpine sunrise.jpg")

# 2 Ocean dusk
a = vgrad([(0, (16, 28, 58)), (.34, (40, 76, 112)), (.52, (246, 146, 92)), (.58, (30, 76, 98)), (1, (8, 30, 46))])
a = sun(a, 620, 620, 74, (255, 210, 150), .4)
yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
for k in range(18):
    y0 = 700 + k * 28
    band = np.exp(-((yy - y0 - 12 * np.sin(xx / 90 + k)) / (5 + k * .5)) ** 2)
    a += (band * .09 * (1 - k / 22))[..., None] * np.array([180, 220, 235], np.float32)
save(grain(np.clip(a, 0, 255)), "Ocean dusk.jpg")

# 3 Desert dunes
a = vgrad([(0, (118, 168, 214)), (.42, (248, 214, 170)), (1, (210, 150, 92))])
for k, (base, col, seed) in enumerate([(560, (196, 140, 96), 4), (700, (218, 160, 104), 11), (850, (172, 110, 72), 19), (1000, (120, 74, 50), 25)]):
    r = ridge(H, W, base, 90 if k < 3 else 60, seed, 2)
    shade = np.linspace(0, 1, W)[None, :, None]
    layer = np.array(col, np.float32)[None, None, :] * (1 - .22 * np.sin(np.linspace(0, 6.28, W))[None, :, None])
    a = over_mountains(a, r, layer[0], 3)
save(grain(a), "Desert dunes.jpg")

# 4 Misty forest
a = vgrad([(0, (196, 210, 200)), (.42, (160, 184, 170)), (1, (70, 104, 92))])
rr = np.random.default_rng(404)
# distant soft ridge
back = Image.new("RGBA", (W, H), (0, 0, 0, 0))
d = ImageDraw.Draw(back)
d.polygon([(0, 760), (300, 690), (720, 730), (1100, 660), (1500, 710), (W, 670), (W, H), (0, H)], fill=(120, 148, 136, 190))
a = np.asarray(Image.alpha_composite(Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).convert("RGBA"), back.filter(ImageFilter.GaussianBlur(8))).convert("RGB"), dtype=np.float32)
layers = [(0.34, (96, 126, 112), 0.55, 120, 250), (0.48, (64, 98, 84), 0.75, 150, 330), (0.64, (40, 72, 60), 0.9, 175, 430), (0.82, (22, 46, 38), 1.0, 210, 560)]
yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
for li, (yfrac, col, alpha_mul, hgt_min, hgt_max) in enumerate(layers):
    layer = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    dd = ImageDraw.Draw(layer)
    base_y = int(H * yfrac)
    x = -60
    while x < W + 80:
        th = int(rr.uniform(hgt_min, hgt_max)) * (1.25 - li * 0.09)
        tw = int(rr.uniform(34, 64) * (1.15 - li * 0.06))
        colv = tuple(int(c * (0.92 + 0.12 * rr.random())) for c in col) + (int(235 * alpha_mul),)
        # simple layered conifer silhouette: stacked triangles + trunk
        dd.rectangle([x + tw // 2 - 3, base_y - th * 0.14, x + tw // 2 + 3, base_y + 260], fill=colv)
        tiers = 5
        for t in range(tiers):
            frac = t / tiers
            ty = base_y - th * (0.12 + frac * 0.85)
            tw_t = tw * (1 - frac * 0.62)
            th_t = th * 0.38
            dd.polygon([(x + tw / 2, ty - th_t * 0.62), (x + tw / 2 - tw_t / 2, ty + th_t * 0.28), (x + tw / 2 + tw_t / 2, ty + th_t * 0.28)], fill=colv)
        x += int(tw * rr.uniform(0.62, 0.95))
    if li < 3:
        layer = layer.filter(ImageFilter.GaussianBlur(1.4 - li * 0.35))
    cur = np.asarray(Image.alpha_composite(Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).convert("RGBA"), layer).convert("RGB"), dtype=np.float32)
    # soft fog band just below each ridge
    fog_y = base_y + 30 + li * 30
    fog = np.exp(-((yy - fog_y) / (110 + li * 25)) ** 2) * (0.42 - li * 0.06)
    a = cur * (1 - fog[..., None]) + np.array([214, 224, 216], np.float32) * fog[..., None]
# dark forest floor swallows the trunks
floor = np.clip((yy - 900) / 170, 0, 1) ** 1.2
floor_col = np.array([20, 44, 36], np.float32)[None, None, :] * (1 - 0.35 * np.clip((yy - 900) / 300, 0, 1)[..., None])
a = a * (1 - floor[..., None] * 0.96) + floor_col * (floor[..., None] * 0.96)
# add a little undergrowth silhouette along the front
ug = Image.new("RGBA", (W, H), (0, 0, 0, 0))
ud = ImageDraw.Draw(ug)
for x in range(-30, W + 40, 46):
    hh = 46 + 34 * rr.random()
    ud.ellipse([x - 42, H - hh - 40, x + 42, H + 60], fill=(17, 37, 30, 235))
ug = ug.filter(ImageFilter.GaussianBlur(1.2))
a = np.asarray(Image.alpha_composite(Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).convert("RGBA"), ug).convert("RGB"), dtype=np.float32)
save(grain(a, 3), "Misty forest.jpg")

# 5 City night
a = vgrad([(0, (10, 14, 34)), (.6, (34, 30, 64)), (.8, (120, 60, 80)), (1, (10, 12, 24))])
im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8))
d = ImageDraw.Draw(im)
x = -20
while x < W:
    bw = int(rng.integers(70, 150)); bh = int(rng.integers(260, 650))
    col = (14 + int(rng.integers(0, 14)), 16 + int(rng.integers(0, 14)), 34 + int(rng.integers(0, 18)))
    d.rectangle([x, H - 250 - bh, x + bw, H - 250], fill=col)
    for wy in range(H - 250 - bh + 18, H - 250 - 20, 26):
        for wx in range(x + 10, x + bw - 10, 20):
            if rng.random() < .38:
                c = (255, 196 + int(rng.integers(0, 50)), 96) if rng.random() < .8 else (150, 220, 255)
                d.rectangle([wx, wy, wx + 8, wy + 12], fill=c)
    x += bw + int(rng.integers(4, 18))
a = np.asarray(im, dtype=np.float32)
a[950:, :, :] = a[700:950][::-1] * .45
save(grain(a), "City night.jpg")

# 6 Astral lake
a = vgrad([(0, (6, 8, 28)), (.35, (24, 28, 70)), (.55, (80, 66, 132)), (.62, (18, 22, 52)), (1, (6, 8, 22))])
stars = rng.random((H, W)) < 0.0016
a[stars] = np.array([235, 238, 255], np.float32)
for seed, col in [(8, (34, 36, 84)), (15, (22, 24, 58))]:
    a = over_mountains(a, ridge(H, W, 700, 110, seed, 3), col)
a[790:, :, :] = a[790:, :, :] * .55 + np.array([12, 16, 40], np.float32) * .45
save(grain(a, 3), "Astral lake.jpg")

# 7 Golden field
a = vgrad([(0, (126, 172, 220)), (.34, (196, 214, 222)), (.56, (252, 224, 172)), (1, (196, 150, 66))])
im = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8)).convert("RGBA")
rr = np.random.default_rng(707)
# distant low ridge
d = ImageDraw.Draw(im)
ridge_pts = [(0, 690)]
for x in range(0, W + 60, 60):
    ridge_pts.append((x, 660 + 34 * np.sin(x / 180) + 16 * np.sin(x / 67 + 1.2)))
ridge_pts += [(W, H), (0, H)]
d.polygon(ridge_pts, fill=(150, 128, 96, 255))
# field gradient with fine horizontal texture
yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
field = np.clip((yy - 640) / 560, 0, 1)
tex = (np.sin(yy / 3.1 + 0.8 * np.sin(xx / 240)) * 0.5 + 0.5) * 0.055
warm = np.array([206, 162, 72], np.float32)[None, None, :] * (1 - field[..., None] * .32) + np.array([120, 86, 44], np.float32)[None, None, :] * (field[..., None] * .32)
arr = np.asarray(im.convert("RGB"), dtype=np.float32)
mask = np.clip((yy - 655) / 40, 0, 1)[..., None]
arr = arr * (1 - mask) + (warm * (1 + tex[..., None])) * mask
im = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8)).convert("RGBA")
d = ImageDraw.Draw(im)
# warm low sun glow (soft, no hard disc)
sun = Image.new("RGBA", (W, H), (0, 0, 0, 0))
sd = ImageDraw.Draw(sun)
sd.ellipse([1140, 520, 1350, 730], fill=(255, 220, 160, 110))
sun = sun.filter(ImageFilter.GaussianBlur(42))
im = Image.alpha_composite(im, sun)
d = ImageDraw.Draw(im)
# lone tree right
tx, ty = 1400, 700
d.rectangle([tx - 7, ty, tx + 7, ty + 190], fill=(46, 34, 26, 255))
canopy = Image.new("RGBA", (W, H), (0, 0, 0, 0))
cd = ImageDraw.Draw(canopy)
for k, (ox, oy, rx, ry) in enumerate([(0, -34, 78, 62), (-54, -8, 56, 48), (56, -10, 60, 48), (8, -74, 50, 42), (-22, -58, 40, 36), (34, -56, 42, 34)]):
    cd.ellipse([tx + ox - rx, ty + oy - ry, tx + ox + rx, ty + oy + ry], fill=(46 + k * 3, 82 + k * 4, 42 + k * 2, 255))
canopy = canopy.filter(ImageFilter.GaussianBlur(1.0))
im = Image.alpha_composite(im, canopy)
# soft dark foreground gradient
fgarr = np.asarray(im.convert("RGB"), dtype=np.float32)
fgy = np.clip((np.arange(H)[:, None] - (H - 190)) / 190, 0, 1)[:, :, None]
fgarr = fgarr * (1 - fgy * 0.30) + np.array([92, 66, 34], np.float32)[None, None, :] * (fgy * 0.30)
save(grain(fgarr, 4), "Golden field.jpg")

# 8 Aurora
a = vgrad([(0, (4, 10, 26)), (.5, (10, 30, 46)), (1, (8, 20, 28))])
yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
for k, (cx, amp, col) in enumerate([(520, 150, (60, 240, 150)), (900, 190, (50, 210, 170)), (1240, 140, (120, 140, 250))]):
    curve = 260 + k * 90 + amp * np.sin(xx / (240 + k * 40) + k)
    band = np.exp(-((yy - curve) / (90 + k * 35)) ** 2) * (0.5 + 0.5 * np.sin(xx / 70 + k * 1.7)) ** 2
    a += band[..., None] * np.array(col, np.float32) * .55
a = over_mountains(a, ridge(H, W, 900, 80, 31, 3), (6, 12, 18))
save(grain(a, 4), "Aurora sky.jpg")

# 9 Red canyon
a = vgrad([(0, (86, 128, 170)), (.4, (238, 186, 146)), (1, (120, 56, 40))])
for k, (base, col, seed) in enumerate([(560, (168, 86, 58), 21), (720, (196, 104, 66), 27), (860, (138, 64, 44), 33), (1000, (92, 42, 34), 39)]):
    a = over_mountains(a, ridge(H, W, base, 70, seed, 3), col)
save(grain(a), "Red canyon.jpg")

# 10 Minimal shore
a = vgrad([(0, (196, 226, 214)), (.32, (104, 176, 178)), (.6, (44, 118, 128)), (.62, (236, 220, 190)), (.72, (246, 232, 204)), (1, (226, 204, 168))])
yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
wave = 690 + 40 * np.sin(xx / 110) + 16 * np.sin(xx / 31)
foam = np.exp(-((yy - wave) / 16) ** 2)
a = a * (1 - foam[..., None] * .85) + np.array([250, 250, 244], np.float32) * foam[..., None] * .85
save(grain(a, 4), "Minimal shore.jpg")

# 11 Blue hour peaks
a = vgrad([(0, (24, 40, 86)), (.45, (92, 120, 178)), (.62, (242, 180, 140)), (1, (70, 84, 120))])
for k, (base, col, seed) in enumerate([(600, (104, 118, 164), 51), (720, (62, 76, 118), 57), (840, (32, 42, 72), 63)]):
    a = over_mountains(a, ridge(H, W, base, 85, seed, 3), col)
save(grain(a), "Blue hour peaks.jpg")

# 12 Soft dunes
a = vgrad([(0, (232, 168, 148)), (.4, (244, 204, 164)), (1, (158, 98, 80))])
for k in range(5):
    y = 480 + k * 140
    a = over_mountains(a, ridge(H, W, y, 60, 70 + k, 2), (150 + k * 10, 96 + k * 6, 82 + k * 4))
save(grain(a), "Soft dunes.jpg")
