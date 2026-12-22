"""Pixora README film — 1920x1080, 60fps, 20.5s.
Motion design + real Pixora 0.13.0 UI captures (film/captures) + procedural demo photos.
Rebuild: python film/src/make_demo_photos.py film/work/photos && python film/src/render_film.py --video film/work/pixora-film-silent.mp4
Stills:  python film/src/render_film.py --stills 1.6,6.2,12.4,18.5 --outdir film/work/stills
Full steps, credits and limits: film/README.md
"""
import sys, math, subprocess, argparse
from pathlib import Path
import numpy as np
from PIL import Image, ImageDraw, ImageFont, ImageFilter, ImageOps

ROOT = Path(__file__).resolve().parents[2]
WORK = ROOT / "film" / "work"
CAP = ROOT / "film" / "captures"
PHOTOS = WORK / "photos"
W, H = 1920, 1080
FPS = 60
DUR = 22.5
NFR = int(round(DUR * FPS))

ACCENT = (243, 116, 45)
ACCENT_SOFT = (255, 160, 96)
OFF = (244, 240, 232)
MUTED = (154, 148, 137)
BG_PANEL = (20, 20, 23)
FONT_REG = "C:/Windows/Fonts/segoeui.ttf"
FONT_SEMI = "C:/Windows/Fonts/seguisb.ttf"
FONT_BOLD = "C:/Windows/Fonts/segoeuib.ttf"
WIN = (220, 184, 1480, 840)
WSX = 1480 / 1568
WSY = 840 / 890

SCENE_B = 4.375
SCENE_C = 8.75
SCENE_D = 13.125
SCENE_E = 17.5


def clamp(x, a=0.0, b=1.0):
    return a if x < a else b if x > b else x


def lerp(a, b, t):
    return a + (b - a) * t


def ease_out_cubic(t):
    t = clamp(t)
    return 1 - (1 - t) ** 3


def ease_in_cubic(t):
    t = clamp(t)
    return t ** 3


def ease_in_out(t):
    t = clamp(t)
    return 4 * t * t * t if t < .5 else 1 - (-2 * t + 2) ** 3 / 2


def ease_out_back(t, c1=1.70158):
    t = clamp(t)
    c3 = c1 + 1.0
    return 1 + c3 * (t - 1) ** 3 + c1 * (t - 1) ** 2


def smooth(a, b, x):
    t = clamp((x - a) / (b - a))
    return t * t * (3 - 2 * t)


def mix(c1, c2, t):
    return tuple(int(round(lerp(a, b, t))) for a, b in zip(c1, c2))


# ---------------- PIL helpers ----------------
def blit(dst, src, x, y, alpha=1.0):
    if alpha <= 0.003 or src is None:
        return
    x = int(round(x)); y = int(round(y))
    dw, dh = dst.size; sw, sh = src.size
    if x >= dw or y >= dh or x + sw <= 0 or y + sh <= 0:
        return
    sx0 = max(0, -x); sy0 = max(0, -y)
    dx0 = max(0, x); dy0 = max(0, y)
    w = min(sw - sx0, dw - dx0); h = min(sh - sy0, dh - dy0)
    if w <= 0 or h <= 0:
        return
    s = src if (sx0 == 0 and sy0 == 0 and w == sw and h == sh) else src.crop((sx0, sy0, sx0 + w, sy0 + h))
    if alpha < 0.997:
        s = s.copy()
        a = s.getchannel("A")
        s.putalpha(a.point(lambda v: int(v * alpha)))
    dst.alpha_composite(s, dest=(dx0, dy0))


def blit_fade(dst, src, x, y, alpha):
    blit(dst, src, x, y, alpha)


def rounded_mask(w, h, r):
    m = Image.new("L", (int(w), int(h)), 0)
    d = ImageDraw.Draw(m)
    d.rounded_rectangle([0, 0, int(w) - 1, int(h) - 1], radius=r, fill=255)
    return m


def make_rounded(im_rgb, w, h, r, border=(255, 255, 255, 20)):
    im = im_rgb.resize((int(w), int(h)), Image.LANCZOS).convert("RGBA")
    im.putalpha(rounded_mask(w, h, r))
    if border:
        ov = Image.new("RGBA", (int(w), int(h)), (0, 0, 0, 0))
        ImageDraw.Draw(ov).rounded_rectangle([0, 0, int(w) - 1, int(h) - 1], radius=r, outline=border, width=1)
        im.alpha_composite(ov)
    return im


def cover_crop(im, w, h):
    iw, ih = im.size
    scale = max(w / iw, h / ih)
    nw, nh = int(math.ceil(iw * scale - 1e-6)), int(math.ceil(ih * scale - 1e-6))
    im2 = im.resize((nw, nh), Image.LANCZOS)
    l = (nw - w) // 2; t = (nh - h) // 2
    return im2.crop((l, t, l + w, t + h))


def resize_box(im, w, h, box):
    return im.resize((int(w), int(h)), Image.BICUBIC, box=box)


def stars_sprite(size, filled, color=ACCENT, dim=(96, 90, 82)):
    ss = 4
    S = size * ss
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    cx = cy = S / 2
    R = S * 0.47; r = R * 0.42
    pts = []
    for i in range(10):
        ang = -math.pi / 2 + i * math.pi / 5
        rad = R if i % 2 == 0 else r
        pts.append((cx + rad * math.cos(ang), cy + rad * math.sin(ang)))
    if filled:
        d.polygon(pts, fill=color + (255,))
    else:
        d.polygon(pts, fill=dim + (170,))
    return img.resize((size, size), Image.LANCZOS)


def badge_sprite(kind, size):
    ss = 4
    S = size * ss
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    pad = int(S * 0.06)
    if kind == "pick":
        d.ellipse([pad, pad, S - pad, S - pad], fill=ACCENT + (255,))
        w = max(2, int(S * 0.085))
        pts = [(S * 0.30, S * 0.52), (S * 0.44, S * 0.66), (S * 0.71, S * 0.35)]
        d.line(pts, fill=(22, 16, 11, 255), width=w, joint="curve")
    else:
        d.ellipse([pad, pad, S - pad, S - pad], fill=(22, 22, 26, 235))
        w = max(2, int(S * 0.05))
        d.ellipse([pad, pad, S - pad, S - pad], outline=(210, 96, 78, 255), width=w)
        w2 = max(2, int(S * 0.075))
        a, b = S * 0.34, S * 0.66
        d.line([(a, a), (b, b)], fill=(230, 118, 96, 255), width=w2)
        d.line([(b, a), (a, b)], fill=(230, 118, 96, 255), width=w2)
    return img.resize((size, size), Image.LANCZOS)


def keycap_sprite(label, size, active=False, kind="P"):
    ss = 4
    S = size * ss
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    r = int(S * 0.22)
    if active:
        col = ACCENT if kind == "P" else (198, 86, 70)
        d.rounded_rectangle([0, 0, S - 1, S - 1], radius=r, fill=col + (255,))
        txt_col = (24, 16, 10, 255)
    else:
        d.rounded_rectangle([0, 0, S - 1, S - 1], radius=r, fill=(32, 31, 35, 255), outline=(70, 68, 76, 255), width=max(2, S // 24))
        txt_col = (214, 208, 198, 255)
    f = ImageFont.truetype(FONT_SEMI, int(S * 0.48))
    d.text((S / 2, S / 2 - S * 0.02), label, font=f, fill=txt_col, anchor="mm")
    return img.resize((size, size), Image.LANCZOS)


def ring_sprite(w, h, r, width, color, glow=True):
    ss = 3
    Wp, Hp = (int(w) + 12) * ss, (int(h) + 12) * ss
    img = Image.new("RGBA", (Wp, Hp), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    px = 6 * ss; pw = int(w) * ss; ph = int(h) * ss; rr = max(2, int(r * ss))
    if glow:
        for gw, ga in ((width * 3.8, 55), (width * 2.2, 95)):
            d.rounded_rectangle([px, px, px + pw, px + ph], radius=rr, outline=color + (ga,), width=max(1, int(gw * ss)))
    d.rounded_rectangle([px, px, px + pw, px + ph], radius=rr, outline=color + (255,), width=max(1, int(width * ss)))
    out = img.resize(((int(w) + 12), (int(h) + 12)), Image.LANCZOS)
    return out


def text_sprite(text, font_path, size, fill, tracking=0.0, ss=1):
    f = ImageFont.truetype(font_path, size * ss)
    bbox = f.getbbox(text, anchor="ls")
    pad = int(4 * ss)
    w = bbox[2] - bbox[0] + pad * 2
    h = bbox[3] - bbox[1] + pad * 2
    img = Image.new("RGBA", (int(w), int(h)), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    x = pad - bbox[0]
    y = pad - bbox[1]
    if abs(tracking) < 1e-9:
        d.text((x, y), text, font=f, fill=fill + (255,), anchor="ls")
    else:
        cx = x
        for ch in text:
            d.text((cx, y), ch, font=f, fill=fill + (255,), anchor="ls")
            cx += f.getlength(ch) + tracking * ss
    if ss != 1:
        img = img.resize((w // ss, h // ss), Image.LANCZOS)
        pad //= ss
        bbox = (bbox[0] / ss, bbox[1] / ss, bbox[2] / ss, bbox[3] / ss)
    # offsets: top-left of sprite relative to (pen_x, baseline_y)
    return img, bbox[0] - pad, bbox[1] - pad, bbox[2] - bbox[0]


def make_headline(tokens, size=64, baseline=140, font_path=FONT_SEMI, tracking=0.0):
    """tokens: list of (text, accent, onset). Returns list of word dicts with final x, y."""
    f = ImageFont.truetype(font_path, size)
    parts = []
    pen = 0.0
    space_w = f.getlength(" ") * 0.95
    for i, (txt, acc, onset) in enumerate(tokens):
        fill = ACCENT if acc else OFF
        sp, ox, oy, inkw = text_sprite(txt, font_path, size, fill, tracking=tracking)
        bbox = f.getbbox(txt, anchor="ls")
        parts.append(dict(txt=txt, sprite=sp, pen=pen, bbox=bbox, onset=onset, acc=acc, ox=ox, oy=oy))
        pen += f.getlength(txt) + (space_w if i < len(tokens) - 1 else 0)
    left = parts[0]["bbox"][0]
    right = parts[-1]["pen"] + parts[-1]["bbox"][2]
    total = right - left
    x0 = (W - total) / 2 - left
    out = []
    for p in parts:
        # sprite top-left so ink sits at baseline
        sx = x0 + p["pen"] + p["ox"]
        sy = baseline + p["oy"]
        out.append(dict(sprite=p["sprite"], x=sx, y=sy, onset=p["onset"], acc=p["acc"]))
    return out, total


def make_cursor_sprites():
    ss = 4
    W0, H0 = 34, 40
    img = Image.new("RGBA", (W0 * ss, H0 * ss), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    pts = [(3, 2), (3, 25.5), (9.6, 19.6), (14.6, 31.2), (19.2, 29.2), (14.2, 17.9), (23.2, 17.9)]
    poly = [(x * ss, y * ss) for x, y in pts]
    # soft shadow
    shp = Image.new("RGBA", img.size, (0, 0, 0, 0))
    ImageDraw.Draw(shp).polygon([(x + 2.2 * ss, y + 2.6 * ss) for x, y in pts], fill=(0, 0, 0, 150))
    shp = shp.filter(ImageFilter.GaussianBlur(2.2 * ss))
    img = Image.alpha_composite(img, shp)
    d = ImageDraw.Draw(img)
    d.polygon(poly, fill=(246, 243, 236, 255))
    d.line(poly + [poly[0]], fill=(18, 18, 22, 255), width=int(1.7 * ss), joint="curve")
    out = img.resize((W0, H0), Image.LANCZOS)
    return out


# ---------------- Orbit ending assets ----------------
ORB_CX, ORB_CY = 960.0, 548.0
ORB_R = 430.0
ORB_K = 0.36
LOGO_CX, LOGO_CY, LOGO_SIZE = 960.0, 530.0, 210.0


def build_orbit_assets(A):
    order_names = ["Alpine sunrise.jpg", "Astral lake.jpg", "Aurora sky.jpg", "Blue hour peaks.jpg", "City night.jpg",
                   "Desert dunes.jpg", "Golden field.jpg", "Minimal shore.jpg", "Misty forest.jpg", "Ocean dusk.jpg",
                   "Red canyon.jpg", "Soft dunes.jpg"]
    bright, dim, bright_blur, dim_blur = [], [], [], []
    for name in order_names:
        base = cover_crop(A["photos"][name], 320, 212).convert("RGBA")
        base.putalpha(rounded_mask(320, 212, 20))
        ov = Image.new("RGBA", (320, 212), (0, 0, 0, 0))
        ImageDraw.Draw(ov).rounded_rectangle([0, 0, 319, 211], radius=20, outline=(255, 255, 255, 52), width=2)
        base.alpha_composite(ov)
        arr = np.asarray(base, dtype=np.float32)
        d_arr = arr.copy()
        d_arr[..., :3] = d_arr[..., :3] * 0.40 + np.array([9, 9, 11], np.float32) * 0.6
        dimmed = Image.fromarray(np.clip(d_arr, 0, 255).astype(np.uint8), "RGBA")
        blur_rgb = base.convert("RGB").filter(ImageFilter.GaussianBlur(2.2)).convert("RGBA")
        blur_rgb.putalpha(base.getchannel("A").filter(ImageFilter.GaussianBlur(1.2)))
        dblur = np.asarray(blur_rgb, dtype=np.float32).copy()
        dblur[..., :3] = dblur[..., :3] * 0.40 + np.array([9, 9, 11], np.float32) * 0.6
        bright.append(base)
        dim.append(dimmed)
        bright_blur.append(blur_rgb)
        dim_blur.append(Image.fromarray(np.clip(dblur, 0, 255).astype(np.uint8), "RGBA"))
    A["orbit_bright"] = bright
    A["orbit_dim"] = dim
    A["orbit_bright_blur"] = bright_blur
    A["orbit_dim_blur"] = dim_blur
    # soft shadow for front cards (display base 160x106)
    sh = Image.new("L", (376, 270), 0)
    ImageDraw.Draw(sh).rounded_rectangle([88, 58, 288, 206], radius=16, fill=180)
    sh = sh.filter(ImageFilter.GaussianBlur(14))
    shimg = Image.new("RGBA", sh.size, (0, 0, 0, 0)); shimg.putalpha(sh)
    A["tile_shadow"] = shimg


# ---------------- Assets ----------------
def build_assets():
    A = {}
    # background
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    v = yy / H
    top = np.array([13, 13, 15], np.float32); mid = np.array([18, 17, 19], np.float32); bot = np.array([9, 9, 11], np.float32)
    a = np.where(v[..., None] < .55, top + (mid - top) * (v[..., None] / .55), mid + (bot - mid) * ((v[..., None] - .55) / .45))
    dx = xx - 960; dy = yy - 500
    r = np.sqrt((dx / 1050) ** 2 + (dy / 720) ** 2)
    glow = np.exp(-(r * 1.9) ** 2) * 0.075
    a = a + glow[..., None] * np.array([243, 116, 45], np.float32)
    rr = np.sqrt(((xx - 960) / 1200) ** 2 + ((yy - 540) / 760) ** 2)
    a *= (1 - 0.28 * np.clip(rr - 0.5, 0, 1.5) / 1.0)[..., None]
    A["bg"] = Image.fromarray(np.clip(a, 0, 255).astype(np.uint8), "RGB").convert("RGBA")
    # closing background: slightly stronger centered glow
    dx2 = xx - 960; dy2 = yy - 540
    r2 = np.sqrt((dx2 / 900) ** 2 + (dy2 / 650) ** 2)
    glow2 = np.exp(-(r2 * 1.7) ** 2) * 0.075
    a2 = np.array(A["bg"].convert("RGB"), np.float32) + glow2[..., None] * np.array([243, 116, 45], np.float32)
    A["bg_close"] = Image.fromarray(np.clip(a2, 0, 255).astype(np.uint8), "RGB").convert("RGBA")

    A["logo"] = Image.open(ROOT / "assets" / "logo.png").convert("RGBA")
    A["logo_small"] = A["logo"].resize((40, 40), Image.LANCZOS)

    # shadow for main window
    w, h, r = 1480, 840, 14
    pad = 96
    m = Image.new("L", (w + pad * 2, h + pad * 2), 0)
    ImageDraw.Draw(m).rounded_rectangle([pad, pad, pad + w, pad + h], radius=r, fill=185)
    m = m.filter(ImageFilter.GaussianBlur(34))
    sh = Image.new("RGBA", m.size, (0, 0, 0, 0)); sh.putalpha(m)
    A["shadow"] = (sh, -pad, -pad + 20)

    # captures
    A["gallery_src"] = Image.open(CAP / "gallery_media.png").convert("RGB")
    A["viewer_src"] = Image.open(CAP / "viewer_info.png").convert("RGB")
    A["video_src"] = Image.open(CAP / "video_controls.png").convert("RGB")
    A["video_hidden_src"] = Image.open(CAP / "video_hidden.png").convert("RGB")

    A["gallery_win"] = make_rounded(A["gallery_src"], 1480, 840, 14)
    A["gallery_scaled_rgb"] = A["gallery_src"].resize((1480, 840), Image.LANCZOS)
    A["tile_anchor"] = (381 * WSX, 191 * WSY)
    A["video_win"] = make_rounded(A["video_src"], 1480, 840, 14)
    vmid = A["video_win"].copy()
    va = np.array(vmid.getchannel("A"))
    va[:70, :] = 0
    va[760:, :] = 0
    vmid.putalpha(Image.fromarray(va, "L"))
    A["video_win_mid"] = vmid
    A["viewer_win_static"] = make_rounded(A["viewer_src"], 1480, 840, 14)
    # viewer chrome pieces for the seamless gallery -> viewer handoff
    vs = A["viewer_src"]
    A["viewer_photo_100"] = Image.open(PHOTOS / "Alpine sunrise.jpg").convert("RGB").resize((1192, 728), Image.LANCZOS, box=(268, 214, 1531, 985)).convert("RGBA")

    def _piece_mask(w, h, top=False, bottom=False):
        m = Image.new("L", (w, h), 0)
        d = ImageDraw.Draw(m)
        d.rounded_rectangle([0, 0, w - 1, h - 1], radius=14, fill=255)
        if top:
            d.rectangle([0, 14, w - 1, h - 1], fill=255)
        if bottom:
            d.rectangle([0, 0, w - 1, h - 15], fill=255)
        return m

    top = vs.crop((0, 0, 1568, 74)).resize((1480, 70), Image.LANCZOS).convert("RGBA")
    top.putalpha(_piece_mask(1480, 70, top=True))
    right = vs.crop((1263, 74, 1568, 845)).resize((288, 728), Image.LANCZOS).convert("RGBA")
    bottom = vs.crop((0, 845, 1568, 890)).resize((1480, 42), Image.LANCZOS).convert("RGBA")
    bottom.putalpha(_piece_mask(1480, 42, bottom=True))
    A["viewer_top"], A["viewer_right"], A["viewer_bottom"] = top, right, bottom

    # panel background for culling scene
    pw, ph = 1480, 840
    panel = Image.new("RGBA", (pw, ph), (0, 0, 0, 0))
    mask = rounded_mask(pw, ph, 14)
    grad = np.zeros((ph, pw, 4), np.uint8)
    gy = np.linspace(0, 1, ph)[:, None]
    base_top = np.array([23, 22, 25], np.float32); base_bot = np.array([16, 16, 19], np.float32)
    col = base_top[None, None, :] + (base_bot - base_top)[None, None, :] * gy[:, :, None]
    grad[..., :3] = col.astype(np.uint8)
    grad[..., 3] = 255
    panel = Image.fromarray(grad, "RGBA")
    panel.putalpha(mask)
    ov = Image.new("RGBA", (pw, ph), (0, 0, 0, 0))
    ImageDraw.Draw(ov).rounded_rectangle([0, 0, pw - 1, ph - 1], radius=14, outline=(255, 255, 255, 22), width=1)
    panel.alpha_composite(ov)
    A["panel_bg"] = panel

    # photos in sorted order matching gallery layout (JPEGs only)
    jpgs = sorted(PHOTOS.glob("*.jpg"))
    order_names = ["Alpine sunrise.jpg", "Astral lake.jpg", "Aurora sky.jpg", "Blue hour peaks.jpg", "City night.jpg",
                   "Desert dunes.jpg", "Golden field.jpg", "Minimal shore.jpg", "Misty forest.jpg", "Ocean dusk.jpg",
                   "Red canyon.jpg", "Soft dunes.jpg"]
    A["photos"] = {n: Image.open(PHOTOS / n).convert("RGB") for n in order_names}
    A["alpine"] = A["photos"]["Alpine sunrise.jpg"]

    # gallery slot geometry in source capture (card photo slots)
    gx = [262, 525, 787, 1050, 1312]
    gy_rows = [83, 345, 608]
    slots = []
    for c in range(5):
        slots.append((gx[c], gy_rows[0], 238, 216))
    for c in range(5):
        slots.append((gx[c], gy_rows[1], 238, 216))
    slots.append((gx[1], gy_rows[2], 238, 216))  # Red canyon
    slots.append((gx[2], gy_rows[2], 238, 216))  # Soft dunes
    A["slots"] = slots
    A["slot_rects_global"] = [(WIN[0] + sx * WSX, WIN[1] + sy * WSY, sw * WSX, sh * WSY) for (sx, sy, sw, sh) in slots]
    A["card_rects_src"] = [(gx[c], y, 238, 238) for y in gy_rows for c in range(5)] + [(gx[1], gy_rows[2], 238, 238), (gx[2], gy_rows[2], 238, 238)]

    # burst tiles: photo crops to 238:216 aspect at 2x target resolution
    tiles = []
    for i, (sx, sy, sw, sh) in enumerate(slots):
        name = order_names[i]
        tile_rgb = cover_crop(A["photos"][name], 2 * 238, 2 * 216)
        tile = tile_rgb.convert("RGBA")
        tile.putalpha(rounded_mask(2 * 238, 2 * 216, 16))
        tiles.append(tile)
    A["tiles"] = tiles

    # headline sprites
    A["hl_A"], wA = make_headline([("Open", False, 0.70), ("a folder.", False, 0.77), ("It's", False, 0.92), ("already", True, 0.99), ("there.", True, 1.06)])
    A["hl_B"], wB = make_headline([("Zoom", False, 4.45), ("in.", False, 4.51), ("Check", False, 4.66), ("the", False, 4.73), ("details.", True, 4.79)])
    A["hl_C"], wC = make_headline([("Keep", False, 8.82), ("the", False, 8.87), ("keepers.", True, 8.93), ("Drop", False, 9.06), ("the", False, 9.11), ("rest.", False, 9.16)])
    A["hl_D"], wD = make_headline([("Play", False, 13.22), ("video.", False, 13.28), ("Then", False, 13.42), ("just", False, 13.47), ("watch.", True, 13.53)])
    print("headline widths:", round(wA), round(wB), round(wC), round(wD))

    # small brand wordmark
    sp, ox, oy, inkw = text_sprite("Pixora", FONT_SEMI, 28, OFF, tracking=-0.4)
    A["brand_word"] = (sp, 122 + ox, 81 + oy)

    # closing text

    # anti-aliased oversized logo for center opening/closing
    A["badges"] = {"pick": badge_sprite("pick", 72), "reject": badge_sprite("reject", 72)}
    A["stars"] = {True: stars_sprite(64, True), False: stars_sprite(64, False)}
    A["keys"] = {
        "P0": keycap_sprite("P", 184, False, "P"), "P1": keycap_sprite("P", 184, True, "P"),
        "X0": keycap_sprite("X", 184, False, "X"), "X1": keycap_sprite("X", 184, True, "X"),
    }
    A["cursor"] = make_cursor_sprites()

    # viewer chrome pieces and dynamic photo region
    # photo viewport in source: x 0..1263, y 74..845; original mapping at 100%: origin (268, 214)
    A["vp"] = (0, 74, 1263, 771)
    A["vp_orig_origin"] = (268, 214)
    # viewer base with static toolbar/title/right panel/bottom; photo region overwritten each frame
    A["viewer_base"] = A["viewer_src"].copy()

    # video controls pieces
    vc = A["video_src"]
    A["vc_top"] = make_rounded(vc.crop((0, 0, 1568, 74)), 1480, 70, 14, border=None)
    A["vc_bottom"] = make_rounded(vc.crop((0, 805, 1568, 890)), 1480, 80, 14, border=None)
    # video hidden full-bleed source cropped of OS title bar
    A["hidden_src"] = A["video_hidden_src"].crop((0, 30, 1568, 890))

    # burst glow
    gs = 760
    gy2, gx2 = np.mgrid[0:gs, 0:gs].astype(np.float32)
    gr = np.sqrt(((gx2 - gs / 2) / (gs * 0.32)) ** 2 + ((gy2 - gs / 2) / (gs * 0.32)) ** 2)
    ga = np.clip(np.exp(-(gr * 2.1) ** 2), 0, 1)
    gimg = np.zeros((gs, gs, 4), np.uint8)
    gimg[..., :3] = (243, 116, 45)
    gimg[..., 3] = (ga * 95).astype(np.uint8)
    A["glow"] = Image.fromarray(gimg, "RGBA")
    build_orbit_assets(A)
    return A


# ---------------- Culling card assets ----------------
CARD_W, CARD_PH = 380, 240
CARD_H = CARD_W * 0 + CARD_PH + 38
CARD_COPS = [
    ("Desert dunes.jpg", "Desert dunes.jpg"),
    ("Alpine sunrise.jpg", "Alpine sunrise.jpg"),
    ("Ocean dusk.jpg", "Ocean dusk.jpg"),
    ("Aurora sky.jpg", "Aurora sky.jpg"),
    ("Astral lake.jpg", "Astral lake.jpg"),
    ("Blue hour peaks.jpg", "Blue hour peaks.jpg"),
    ("Misty forest.jpg", "Misty forest.jpg"),
    ("Red canyon.jpg", "Red canyon.jpg"),
]


def make_card(photo_rgb, name):
    ss = 2
    w, ph, ch = CARD_W * ss, CARD_PH * ss, 38 * ss
    h = ph + ch
    card = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    photo = cover_crop(photo_rgb, w, ph)
    card.paste(photo, (0, 0))
    cap = Image.new("RGBA", (w, ch), (19, 23, 33, 255))
    card.paste(cap, (0, ph))
    d = ImageDraw.Draw(card)
    f = ImageFont.truetype(FONT_REG, 15 * ss)
    d.text((14 * ss, ph + ch / 2 - 1 * ss), name, font=f, fill=(216, 213, 207, 255), anchor="lm")
    mask = rounded_mask(w, h, 10 * ss)
    card.putalpha(mask)
    ov = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    ImageDraw.Draw(ov).rounded_rectangle([ss // 2, ss // 2, w - 1 - ss // 2, h - 1 - ss // 2], radius=10 * ss, outline=(255, 255, 255, 26), width=ss)
    card.alpha_composite(ov)
    card = card.resize((CARD_W, CARD_H), Image.LANCZOS)
    gray = ImageOps.grayscale(card.convert("RGB"))
    gray = ImageOps.autocontrast(gray, cutoff=0)
    gray = Image.eval(gray, lambda v: int(v * 0.62 + 8))
    gray_rgba = gray.convert("RGBA")
    gray_rgba.putalpha(card.getchannel("A"))
    return card, gray_rgba


def build_cull_assets(A):
    cards, grays = [], []
    for photo_name, cap_name in CARD_COPS:
        c, g = make_card(A["photos"][photo_name], cap_name)
        cards.append(c); grays.append(g)
    A["cards"] = cards
    A["grays"] = grays


# ---------------- Scene drawing ----------------
def draw_headline(canvas, words, t, exit_start, exit_dur=0.18, exit_val=None):
    for i, wd in enumerate(words):
        t_in = t - wd["onset"]
        if t_in <= 0:
            continue
        a_in = ease_out_cubic(t_in / 0.24)
        y = wd["y"] + (1 - a_in) * 18
        a = a_in
        if t > exit_start:
            ep = clamp((t - exit_start - i * 0.010) / exit_dur)
            a *= 1 - ease_in_cubic(ep)
            y -= 14 * ease_in_cubic(ep)
        blit(canvas, wd["sprite"], wd["x"], y, a)


def draw_brand(canvas, A, alpha=1.0, dy=0.0):
    if alpha <= 0:
        return
    blit(canvas, A["logo_small"], 68, 50 + dy, alpha)
    sp, x, y = A["brand_word"]
    blit(canvas, sp, x, y + dy, alpha)


def draw_scene_A(canvas, t, A):
    # panel destination fade-in (shadow stays under the window for the whole scene)
    panel_a = smooth(0.30, 0.62, t)
    cap_a = smooth(0.80, 1.05, t)
    sh, sdx, sdy = A["shadow"]
    if panel_a > 0:
        blit(canvas, sh, WIN[0] + sdx, WIN[1] + sdy, panel_a)
        if t < 1.06:
            blit(canvas, A["panel_bg"], WIN[0], WIN[1], panel_a * (1 - cap_a))

    # burst tiles (before capture takes over)
    center = (960.0, 486.0)
    if t < 1.06:
        for i, tile in enumerate(A["tiles"]):
            t0 = 0.08 + 0.018 * i
            dur = 0.58
            u = clamp((t - t0) / dur)
            if t < t0:
                continue
            e = ease_out_cubic(u)
            tx, ty, tw, th = A["slot_rects_global"][i]
            tcx, tcy = tx + tw / 2, ty + th / 2
            mx, my = (center[0] + tcx) / 2, (center[1] + tcy) / 2
            dxv, dyv = tcx - center[0], tcy - center[1]
            L = math.hypot(dxv, dyv) or 1.0
            arc = 62 * (1 if i % 2 == 0 else -1) * (0.7 + 0.3 * (i % 5) / 4)
            cx = mx + (-dyv / L) * arc
            cy = my + (dxv / L) * arc
            x = (1 - e) ** 2 * center[0] + 2 * (1 - e) * e * cx + e ** 2 * tcx
            y = (1 - e) ** 2 * center[1] + 2 * (1 - e) * e * cy + e ** 2 * tcy
            sc = lerp(0.18, 1.0, e) * (1 + 0.04 * math.sin(min(1.0, max(0.0, (t - (t0 + dur)) / 0.12)) * math.pi)) if u >= 1 else lerp(0.18, 1.0, e)
            ang = lerp((12 if i % 2 else -12) * (0.5 + (i % 3) * 0.25), 0.0, e)
            wpx = max(2, int(round(tw * sc)))
            hpx = max(2, int(round(th * sc)))
            tt = tile.resize((wpx, hpx), Image.BICUBIC)
            if abs(ang) > 0.05:
                tt = tt.rotate(ang, resample=Image.BICUBIC, expand=True)
            blit(canvas, tt, x - tt.width / 2, y - tt.height / 2, 1 - cap_a if cap_a > 0 else 1.0)

    # gallery window: normal, then one high-res photo lifts out of the grid into the viewer
    ZOOM_START = 2.55
    if cap_a > 0:
        if t < ZOOM_START:
            blit(canvas, A["gallery_win"], WIN[0], WIN[1], cap_a)
        else:
            pl = ease_in_out((t - ZOOM_START) / (SCENE_B - 0.035 - ZOOM_START))
            blit(canvas, A["gallery_win"], WIN[0], WIN[1], cap_a * (1 - smooth(0.04, 0.48, pl)))
            blit(canvas, A["panel_bg"], WIN[0], WIN[1], smooth(0.20, 0.55, pl))
            # interpolate rect + source crop from gallery thumbnail to the viewer 100% viewport
            x0, y0, w0, h0 = 467.3, 262.3, 224.6, 203.9
            x1, y1, w1, h1 = WIN[0], WIN[1] + 74 * WSY, 1263 * WSX, 771 * WSY
            rx = lerp(x0, x1, pl); ry = lerp(y0, y1, pl)
            rw = lerp(w0, w1, pl); rh = lerp(h0, h1, pl)
            s0 = (238.94, 0.0, 1561.06, 1200.0)
            s1 = (268.0, 214.0, 1531.0, 985.0)
            box = tuple(lerp(a, b, pl) for a, b in zip(s0, s1))
            pw, ph = max(2, int(round(rw))), max(2, int(round(rh)))
            ph_img = A["alpine"].resize((pw, ph), Image.LANCZOS, box=box).convert("RGBA")
            rad = int(round(lerp(10, 0, pl)))
            if rad > 0:
                ph_img.putalpha(rounded_mask(pw, ph, rad))
            # soft shadow under the lifting photo
            sh_a = smooth(0.0, 0.25, pl) * (1 - smooth(0.75, 1.0, pl))
            if sh_a > 0:
                pad = 40
                shm = Image.new("L", (pw + pad * 2, ph + pad * 2), 0)
                ImageDraw.Draw(shm).rounded_rectangle([pad, pad + 6, pad + pw, pad + ph + 6], radius=max(2, rad), fill=150)
                shm = shm.filter(ImageFilter.GaussianBlur(22))
                shimg = Image.new("RGBA", shm.size, (0, 0, 0, 0)); shimg.putalpha(shm)
                blit(canvas, shimg, rx - pad, ry - pad, sh_a)
            blit(canvas, ph_img, rx, ry, cap_a)
            if pl < 0.6:
                rimg = ring_sprite(rw, rh, max(2, rad), 3.0, ACCENT)
                blit(canvas, rimg, rx - 6, ry - 6, cap_a * (1 - smooth(0.08, 0.45, pl)))

    # cursor + click ripple + selection ring in gallery space (pre-zoom)
    if 1.05 <= t < ZOOM_START + 0.14:
        # tile card center in full-frame coords
        card_x = WIN[0] + 262 * WSX; card_y = WIN[1] + 80 * WSY
        card_w = 238 * WSX; card_h = 240 * WSY
        tc_x = card_x + card_w / 2; tc_y = card_y + card_h / 2
        p_c = ease_in_out((t - 1.22) / 0.94)
        if t >= 1.22:
            cx = lerp(1260, tc_x - 8, p_c)
            cy = lerp(840, tc_y + 6, p_c)
        else:
            cx, cy = 1260, 840
        cur = A["cursor"]
        press = 0.0
        if 2.18 <= t <= 2.34:
            press = math.sin(clamp((t - 2.18) / 0.16) * math.pi)
        # click ripple
        if 2.20 <= t <= 2.50:
            rp = (t - 2.20) / 0.30
            rr = 10 + 34 * ease_out_cubic(rp)
            ripple = Image.new("RGBA", (int(rr * 2 + 8), int(rr * 2 + 8)), (0, 0, 0, 0))
            ImageDraw.Draw(ripple).ellipse([4, 4, int(rr * 2 + 4), int(rr * 2 + 4)], outline=ACCENT + (int(220 * (1 - rp) ** 1.2),), width=3)
            blit(canvas, ripple, cx - rr - 4, cy - rr - 4, 1.0)
        cs = cur.resize((int(round(cur.width * (1 - 0.14 * press))), int(round(cur.height * (1 - 0.14 * press)))), Image.LANCZOS)
        cur_a = smooth(1.08, 1.24, t) * (1 - smooth(2.52, 2.64, t))
        blit(canvas, cs, cx - 3, cy - 3, cur_a)
        # selection ring pops at click, pulses once before zoom
        if t >= 2.20:
            ra = smooth(2.20, 2.30, t) * (1 - smooth(2.56, 2.68, t))
            pop = 1 + 0.06 * (1 - ease_out_cubic(clamp((t - 2.20) / 0.18))) + 0.015 * math.sin(max(0.0, (t - 2.36)) * 14)
            ring = ring_sprite(card_w, card_h, 12, 3.0, ACCENT)
            blit(canvas, ring, card_x + card_w / 2 - ring.width * pop / 2, card_y + card_h / 2 - ring.height * pop / 2, ra)

    # logo -> top-left lockup
    if t < 0.88:
        mv = ease_in_out((t - 0.22) / 0.62)
        size = lerp(214, 40, mv)
        cx = lerp(960, 88, mv); cy = lerp(486, 70, mv)
        appear = ease_out_cubic(t / 0.14)
        scale = (0.9 + 0.1 * appear)
        lx, ly = (960, 486) if t < 0.22 else (cx, cy)
        sz = max(4, int(round(lerp(214, 40, mv) * scale)))
        logo_r = A["logo"].resize((sz, sz), Image.LANCZOS)
        ga = (1 - mv) * 0.85 * appear
        if ga > 0.01:
            gls = int(760 * (0.75 + 0.25 * (1 - mv)))
            gl = A["glow"].resize((gls, gls), Image.BILINEAR)
            blit(canvas, gl, lx - gl.width / 2, ly - gl.height / 2, ga)
        blit(canvas, logo_r, lx - sz / 2, ly - sz / 2, appear)
        wa = smooth(0.54, 0.84, t)
        if wa > 0:
            sp, x, y = A["brand_word"]
            blit(canvas, sp, x + (1 - ease_out_cubic(wa)) * -8, y, wa)
    else:
        blit(canvas, A["logo_small"], 68, 50, 1.0)
        sp, x, y = A["brand_word"]
        blit(canvas, sp, x, y, 1.0)

    # headline (stays above the crashing zoom until near the cut)
    if t >= 0.68:
        draw_headline(canvas, A["hl_A"], t, exit_start=3.76, exit_dur=0.16)


def render_viewer_source(t, A):
    """Compose 1568x890 viewer capture with dynamic zoom + pan on the photo area and live zoom pill."""
    z = 1.0
    pan_x = pan_y = 0.0
    if t < 4.95:
        z = 1.0
    elif t < 5.70:
        z = 1.0 + 1.0 * ease_in_out((t - 4.95) / 0.75)
    elif t < 7.05:
        z = 2.0
        if t > 5.80:
            p = ease_in_out((t - 5.80) / 0.75)
            pan_x = 170.0 * p
            pan_y = 92.0 * p
            if t > 6.55:
                extra = ease_in_out((t - 6.55) / 0.50)
                pan_x += 26.0 * extra
                pan_y += 14.0 * extra
    elif t < 7.78:
        p = ease_in_out((t - 7.05) / 0.73)
        z = lerp(2.0, 1.0, p)
        pan_x = 196.0 * (1 - p)
        pan_y = 106.0 * (1 - p)
    else:
        z = 1.0
    base = A["viewer_base"].copy()
    vx0, vy0, vw, vh = A["vp"]
    ox0, oy0 = A["vp_orig_origin"]
    vx, vy = 820.0, 330.0
    O_x, O_y = ox0 + vx, oy0 + vy
    x0 = O_x - vx / z + pan_x / max(z, 1.0) * z  # pan in viewport-equivalent original pixels
    y0 = O_y - vy / z + pan_y / max(z, 1.0) * z
    # clamp crop to image bounds (1800x1200)
    cw, ch = vw / z, vh / z
    x0 = min(max(0.0, x0), 1800.0 - cw)
    y0 = min(max(0.0, y0), 1200.0 - ch)
    box = (x0, y0, x0 + cw, y0 + ch)
    crop = A["alpine"].resize((vw, vh), Image.BICUBIC, box=box)
    base.paste(crop, (vx0, vy0))
    # live zoom pill at source coords (1289,851,95,31)
    d = ImageDraw.Draw(base, "RGBA")
    px, py, pw, ph = 1289, 851, 95, 31
    lift = clamp((z - 1.0) * 2.5, 0, 1)
    col = mix((122, 122, 128), ACCENT, lift)
    d.rounded_rectangle([px, py, px + pw, py + ph], radius=8, fill=(17, 17, 20, 255), outline=col + (255,), width=2)
    f = ImageFont.truetype(FONT_SEMI, 15)
    d.text((px + 15, py + ph / 2 - 1), f"{int(round(z * 100))}%", font=f, fill=(232, 232, 235, 255), anchor="lm")
    chx, chy = px + 73, py + ph / 2 - 1
    d.line([(chx - 5, chy - 2), (chx, chy + 3), (chx + 5, chy - 2)], fill=(210, 210, 214, 255), width=2, joint="curve")
    return base, z


def draw_scene_B(canvas, t, A):
    sh, sdx, sdy = A["shadow"]
    blit(canvas, sh, WIN[0] + sdx, WIN[1] + sdy, 1.0)
    if t < 4.80:
        # seamless handoff: photo already sits in place; viewer chrome slides in around it
        ent = t - SCENE_B
        blit(canvas, A["panel_bg"], WIN[0], WIN[1], 1.0)
        blit(canvas, A["viewer_photo_100"], WIN[0], WIN[1] + 70, 1.0)
        et = ease_out_cubic(clamp(ent / 0.30))
        er = ease_out_cubic(clamp((ent - 0.05) / 0.34))
        eb = ease_out_cubic(clamp((ent - 0.02) / 0.30))
        blit(canvas, A["viewer_top"], WIN[0], WIN[1] - 24 * (1 - et), et)
        blit(canvas, A["viewer_right"], WIN[0] + 1192 + 30 * (1 - er), WIN[1] + 70, er)
        blit(canvas, A["viewer_bottom"], WIN[0], WIN[1] + 798 + 20 * (1 - eb), eb)
    elif t < 4.95 or t >= 7.78:
        blit(canvas, A["viewer_win_static"], WIN[0], WIN[1], 1.0)
    else:
        src, z = render_viewer_source(t, A)
        win = make_rounded(src, 1480, 840, 14)
        blit(canvas, win, WIN[0], WIN[1], 1.0)
    draw_brand(canvas, A, 1.0)
    draw_headline(canvas, A["hl_B"], t, exit_start=8.34, exit_dur=0.16)


# cull timeline
C_EVENTS = [
    (9.0625, "X", 0),
    (9.375, "P", 1),
    (9.6875, "X", 2),
    (10.0, "P", 3),
    (10.3125, "P", 4),
]
P_STARS = {1: 5, 3: 4, 4: 5}
REFLOW_START = 10.82
REFLOW_DUR = 0.54
LEAVE_START = 10.70
LEAVE_DUR = 0.34
INIT_GRID = dict(w=286, h=286 / CARD_W * CARD_H, gx=24, gy=24, x0=132, y0=128)
REF_GRID = dict(w=380, h=CARD_H, gx=28, gy=28, x0=142, y0=94)
KEEP_ORDER = [1, 3, 4, 5, 6, 7]


def initial_rect(i):
    g = INIT_GRID
    col = i % 4; row = i // 4
    return (g["x0"] + col * (g["w"] + g["gx"]), g["y0"] + row * (g["h"] + g["gy"]), g["w"], g["h"])


def reflow_rect(i):
    g = REF_GRID
    pos = KEEP_ORDER.index(i)
    col = pos % 3; row = pos // 3
    return (g["x0"] + col * (g["w"] + g["gx"]), g["y0"] + row * (g["h"] + g["gy"]), g["w"], g["h"])


def card_rect_at(i, t):
    r0 = initial_rect(i)
    if i in KEEP_ORDER and t > REFLOW_START:
        p = ease_in_out((t - REFLOW_START) / REFLOW_DUR)
        r1 = reflow_rect(i)
        return tuple(lerp(a, b, p) for a, b in zip(r0, r1))
    return r0


def draw_scene_C(canvas, t, A):
    sh, sdx, sdy = A["shadow"]
    exit_x = ease_in_out(clamp((t - 12.86) / 0.24))
    exit_a = 1.0 - exit_x
    exit_dy = -18.0 * exit_x
    sh_a = 1.0 - smooth(12.92, 13.10, t)
    if sh_a > 0:
        blit(canvas, sh, WIN[0] + sdx, WIN[1] + sdy, sh_a)

    # previous viewer window recedes into the dark panel
    if t < 8.90:
        vo = smooth(8.54, 8.86, t)
        if vo < 1.0:
            sc = lerp(1.0, 0.962, vo)
            wv = A["viewer_win_static"].resize((max(2, int(round(1480 * sc))), max(2, int(round(840 * sc)))), Image.LANCZOS)
            blit(canvas, wv, WIN[0] + 1480 * (1 - sc) / 2, WIN[1] + 840 * (1 - sc) / 2, 1.0 - vo)

    ent_bg = smooth(8.58, 8.82, t)
    if ent_bg > 0 and exit_a > 0:
        panel = Image.new("RGBA", (1480, 840), (0, 0, 0, 0))
        states = {}
        for (te, kind, idx) in C_EVENTS:
            states[idx] = (kind, te)

        def leave_q(i):
            return ease_in_cubic(clamp((t - LEAVE_START) / LEAVE_DUR))

        # card geometry incl. staggered rise/scale entry and reject drop
        geo = {}
        for i in range(8):
            x, y, w, h = card_rect_at(i, t)
            ce_p = clamp((t - (8.64 + i * 0.018)) / 0.28)
            ce = ease_out_cubic(ce_p)
            if ce_p <= 0:
                continue
            x, y, w, h, alpha, ce = _cull_card_geom(card_rect_at(i, t), ce_p)
            if i in states and states[i][0] == "X":
                q = leave_q(i)
                if q >= 1.0:
                    continue
                ls = 1.0 - 0.08 * q
                w2, h2 = w * ls, h * ls
                x += (w - w2) / 2
                y += (h - h2) / 2 + 46 * q
                w, h = w2, h2
                alpha *= (1 - q)
            geo[i] = (x, y, w, h, alpha, ce)

        # cards
        for i in range(8):
            if i not in geo:
                continue
            x, y, w, h, alpha, ce = geo[i]
            xi, yi = int(round(x)), int(round(y))
            wi, hi = max(4, int(round(w))), max(4, int(round(h)))
            card = A["cards"][i].resize((wi, hi), Image.BICUBIC)
            if i in states and states[i][0] == "X":
                q = ease_out_cubic((t - states[i][1]) / 0.16)
                if q > 0:
                    alpha *= (1 - 0.20 * q)
                    gray = A["grays"][i].resize((wi, hi), Image.BICUBIC)
                    blit(panel, gray, xi, yi, q * 0.92)
            blit(panel, card, xi, yi, alpha)

        # overlays: badges + stars (all events happen after entry completes)
        for i in range(8):
            if i not in states:
                continue
            kind, te = states[i]
            if t < te or i not in geo:
                continue
            x, y, w, h, alpha, ce = geo[i]
            k = w / CARD_W
            o_alpha = alpha
            dt = t - te
            pop = 1 + 0.42 * (1 - ease_out_cubic(clamp(dt / 0.20)))
            bs = max(6, int(round(28 * k * pop)))
            ba = clamp(dt / 0.07) * o_alpha
            bsp = A["badges"]["pick" if kind == "P" else "reject"].resize((bs, bs), Image.LANCZOS)
            bcx = x + w - 16 * k
            bcy = y + 16 * k
            blit(panel, bsp, bcx - bs / 2, bcy - bs / 2, ba)
            if kind == "P":
                n = P_STARS[i]
                star0_x = x + (CARD_W - 14 - (5 * 15 + 4 * 5)) * k
                star_cy = y + (CARD_PH + 38 / 2) * k
                for s_i in range(5):
                    filled = t >= te + 0.07 + s_i * 0.036 and s_i < n
                    sz = max(4, int(round(15 * k)))
                    cx_s = star0_x + (s_i * 20 + 7.5) * k
                    if filled:
                        p = clamp((t - (te + 0.07 + s_i * 0.036)) / 0.16)
                        sc = 1 + 0.45 * (1 - ease_out_cubic(p))
                        ssize = max(4, int(round(sz * sc)))
                        sp = A["stars"][True].resize((ssize, ssize), Image.LANCZOS)
                        blit(panel, sp, cx_s - ssize / 2, star_cy - ssize / 2, o_alpha)
                    else:
                        sp = A["stars"][False].resize((sz, sz), Image.LANCZOS)
                        blit(panel, sp, cx_s - sz / 2, star_cy - sz / 2, o_alpha * 0.9)

        # selection ring (moves between cards on each event, fades after last)
        sel = None; sel_prev = None; sel_p = 1.0
        if t >= 8.96 and t < 10.54:
            if t < C_EVENTS[0][0]:
                sel = 0
            else:
                for j, (te, kind, idx) in enumerate(C_EVENTS):
                    if t >= te:
                        if j < len(C_EVENTS) - 1:
                            te_next = C_EVENTS[j + 1][0]
                            if t < te_next:
                                sel_prev = idx; sel = C_EVENTS[j + 1][2]; sel_p = ease_out_cubic(clamp((t - te) / 0.11))
                            else:
                                sel_prev = None
                        else:
                            if t < te + 0.10:
                                sel = idx; sel_p = 1.0
                            else:
                                sel = None
            ring_a = smooth(8.96, 9.04, t) * (1 - smooth(10.36, 10.54, t))
        else:
            ring_a = 0.0
        if sel is not None and ring_a > 0:
            r = card_rect_at(sel, t)
            if sel_prev is not None and sel_p < 1:
                rp = card_rect_at(sel_prev, t)
                r = tuple(lerp(a, b, sel_p) for a, b in zip(rp, r))
            x, y, w, h = r
            ring = ring_sprite(w + 4, h + 4, 12, 2.6, ACCENT)
            blit(panel, ring, x - 2 - 6, y - 2 - 6, ring_a)

        # keycaps bottom center
        kc_a = smooth(8.96, 9.08, t) * (1 - smooth(10.62, 10.78, t))
        if kc_a > 0:
            base_sz = 50
            gap = 14
            cx0 = 740 - (base_sz * 2 + gap) / 2
            ky = 672
            for j, (label, kind) in enumerate((("P", "P"), ("X", "X"))):
                active = False
                for (te, ev_kind, _) in C_EVENTS:
                    if ev_kind == kind and te - 0.025 <= t <= te + 0.15:
                        active = True
                spr = A["keys"][f"{kind}{1 if active else 0}"].resize((int(base_sz * (1.06 if active else 1.0)),) * 2, Image.LANCZOS)
                px = cx0 + j * (base_sz + gap) - (spr.width - base_sz) / 2
                py = ky - (spr.height - base_sz) / 2
                blit(panel, spr, px, py, kc_a * (1.0 if active else 0.82))

        # toast
        if t >= 10.80:
            ta = smooth(10.80, 10.94, t) * (1 - smooth(12.82, 13.02, t))
            ty = 756 + (1 - ease_out_cubic((t - 10.80) / 0.18)) * 10
            pill = Image.new("RGBA", (372, 42), (0, 0, 0, 0))
            d = ImageDraw.Draw(pill)
            d.rounded_rectangle([0, 0, 371, 41], radius=21, fill=(28, 27, 31, 240), outline=(62, 59, 66, 255), width=1)
            f = ImageFont.truetype(FONT_REG, 16)
            d.text((48, 20), "2 rejected photos moved to _rejected", font=f, fill=(226, 221, 212, 255), anchor="lm")
            d.ellipse([14, 11, 34, 31], fill=ACCENT + (255,))
            d.line([(19, 21), (23, 25), (29, 17)], fill=(26, 18, 12, 255), width=2, joint="curve")
            blit(panel, pill, 740 - 186, ty, ta)

        blit(canvas, A["panel_bg"], WIN[0], WIN[1] + exit_dy, ent_bg * exit_a)
        if exit_a < 0.997:
            pa = panel.getchannel("A").point(lambda v: int(v * exit_a))
            panel.putalpha(pa)
        blit(canvas, panel, WIN[0], WIN[1] + exit_dy, 1.0)

    draw_brand(canvas, A, 1.0)
    draw_headline(canvas, A["hl_C"], t, exit_start=12.74, exit_dur=0.16)


def _cull_card_geom(rect, ce_p):
    """Card entry: rise 26 px and scale 0.86 -> 1 while fading in."""
    x, y, w, h = rect
    ce = ease_out_cubic(ce_p)
    cs = 0.86 + 0.14 * ce
    w2, h2 = w * cs, h * cs
    x = x + (w - w2) / 2
    y = y + (h - h2) / 2 + 26.0 * (1 - ce)
    return x, y, w2, h2, ce, ce


def render_hidden_full(A, zoom=1.0):
    src = A["hidden_src"]
    sw, sh = src.size
    aspect = W / H
    bh = sh / zoom
    bw = bh * aspect
    if bw > sw / zoom:
        bw = sw / zoom; bh = bw / aspect
    cx, cy = sw / 2, sh / 2
    box = (cx - bw / 2, cy - bh / 2, cx + bw / 2, cy + bh / 2)
    return src.resize((W, H), Image.LANCZOS, box=box)


def draw_scene_D(canvas, t, A):
    if t < 15.0:
        # windowed video viewer: slides in after the culling board clears
        sh, sdx, sdy = A["shadow"]
        ent = smooth(12.94, 13.26, t)
        ee = ease_out_cubic(clamp((t - 12.94) / 0.30))
        if ent > 0:
            blit(canvas, sh, WIN[0] + sdx, WIN[1] + sdy + 16 * (1 - ee), ent)
        p = ease_in_out((t - 13.2) / 1.65)
        zoom = 1 + 0.022 * p
        base = A["video_src"].copy()
        vw, vh = 1568, 731
        crop = base.crop((0, 74, vw, 74 + vh)).resize((vw, vh), Image.BICUBIC, box=(vw * (1 - 1 / zoom) / 2, vh * (1 - 1 / zoom) / 2, vw - vw * (1 - 1 / zoom) / 2, vh - vh * (1 - 1 / zoom) / 2))
        base.paste(crop, (0, 74))
        win = make_rounded(base, 1480, 840, 14)
        if ent > 0:
            sc = 0.972 + 0.028 * ee
            dy = 20 * (1 - ee)
            if sc < 0.999:
                wv = win.resize((max(2, int(round(1480 * sc))), max(2, int(round(840 * sc)))), Image.LANCZOS)
                blit(canvas, wv, WIN[0] + 1480 * (1 - sc) / 2, WIN[1] + 840 * (1 - sc) / 2 + dy, ent)
            else:
                blit(canvas, win, WIN[0], WIN[1] + dy, ent)
        draw_brand(canvas, A, 1.0)
        draw_headline(canvas, A["hl_D"], t, exit_start=15.0, exit_dur=0.14, exit_val=None)
        return

    # full-bleed hold or transition
    if t < 15.55:
        p = clamp((t - 15.0) / 0.55)
        e = ease_in_out(p)
        # hidden video layer expands from window rect to full bleed
        rw = lerp(1480, W, e); rh = lerp(840, H, e)
        rx = lerp(WIN[0], 0, e); ry = lerp(WIN[1], 0, e)
        zoom = 1.0
        full = render_hidden_full(A, zoom)
        rw_i, rh_i = int(round(rw)), int(round(rh))
        rsz = full.resize((rw_i, rh_i), Image.BILINEAR)
        rad = int(round(lerp(14, 0, e)))
        if rad > 0:
            rsz = rsz.convert("RGBA"); rsz.putalpha(rounded_mask(rw_i, rh_i, rad))
        else:
            rsz = rsz.convert("RGBA")
        ha = smooth(0.03, 0.30, p)
        blit(canvas, rsz, rx, ry, ha)
        # controls window fading, strips sliding out
        ctrl_a = 1 - smooth(0.20, 0.48, p)
        blit(canvas, A["video_win_mid"], WIN[0], WIN[1], ctrl_a)
        slide = ease_out_cubic(clamp(p / 0.72))
        strip_a = 1 - smooth(0.04, 0.56, p)
        blit(canvas, A["vc_top"], WIN[0], WIN[1] - 112 * slide, strip_a)
        blit(canvas, A["vc_bottom"], WIN[0], WIN[1] + 840 - 80 + 142 * slide, strip_a)
        # brand + headline leave quickly at start
        la = 1 - smooth(0.0, 0.38, p)
        if la > 0:
            draw_brand(canvas, A, la, dy=-10 * ease_in_cubic(p))
            for i, wd in enumerate(A["hl_D"]):
                ea = 1 - smooth(0.0, 0.30, p)
                blit(canvas, wd["sprite"], wd["x"], wd["y"] - 12 * ease_in_cubic(p), ea)
        return

    # full-bleed video hold 15.55 .. 17.6, fading to closing background
    zoom = 1.0 + 0.06 * ease_in_out((t - 15.55) / (17.55 - 15.55))
    full = render_hidden_full(A, min(zoom, 1.06))
    blit(canvas, full.convert("RGBA"), 0, 0, 1.0)
    # subtle vignette on full bleed
    b = smooth(17.12, 17.60, t)
    if b > 0:
        bg = A["bg_close"]
        blit(canvas, bg, 0, 0, b)


def draw_scene_E(canvas, t, A):
    """Logo-only closing: the 12 photos fly out from behind the mark, orbit in 3D, then dissolve into it."""
    T_ENTER0, ENTER_STAGGER, FLIGHT_DUR = 17.70, 0.028, 0.60
    T_ROT0, T_ROT1 = 17.98, 20.24
    ORBIT_TOTAL = 360.0
    T_MERGE0, T_MERGE1 = 19.68, 20.40
    T_LOCK = 20.42

    lock_pulse = math.exp(-((t - T_LOCK) / 0.17) ** 2) if t >= 20.20 else 0.0

    # ---- orbit: smooth acceleration and deceleration (C1), one full turn ----
    if t < T_ROT0:
        psi = 30.0
    else:
        u = clamp((t - T_ROT0) / (T_ROT1 - T_ROT0))
        psi = 30.0 + ORBIT_TOTAL * (u * u * (3 - 2 * u))
    merge = smooth(T_MERGE0, T_MERGE1, t)

    # ---- cards: fly out from behind the mark, orbit, spiral inward and fade ----
    tiles_under, tiles_front = [], []
    for i in range(12):
        fp = clamp((t - (T_ENTER0 + i * ENTER_STAGGER)) / FLIGHT_DUR)
        if fp <= 0 or merge >= 1.0:
            continue
        e = smooth(0.0, 1.0, fp)
        angle_deg = psi - i * 30.0
        theta = math.radians(angle_deg)
        depth = math.sin(theta)
        cosv = math.cos(theta)
        orbit_reach = ORB_R * (1.0 - 0.46 * merge)
        reach = lerp(58.0, orbit_reach, e)
        x = ORB_CX + reach * cosv
        y = ORB_CY + reach * ORB_K * depth
        persp = 1.0 + 0.34 * depth
        wf = 0.16 + 0.84 * (abs(math.sin(theta)) ** 0.85)
        sc = persp * (0.34 + 0.66 * e) * (1.0 - 0.60 * merge)
        tw = max(4, int(round(160 * sc * wf)))
        th = max(4, int(round(106 * sc)))
        q = clamp(0.62 * (1 - (depth + 1) / 2) + 0.26 * (1 - wf))
        bq = clamp(-depth * 1.35, 0, 1) * 0.92
        if bq > 0.02:
            hi = Image.blend(A["orbit_bright"][i], A["orbit_bright_blur"][i], bq)
            lo = Image.blend(A["orbit_dim"][i], A["orbit_dim_blur"][i], bq)
        else:
            hi, lo = A["orbit_bright"][i], A["orbit_dim"][i]
        img = Image.blend(hi, lo, q).resize((tw, th), Image.LANCZOS)
        alpha = smooth(0.0, 0.30, fp) * (1.0 - smooth(0.0, 1.0, merge))
        item = (depth, x, y, tw, th, img, alpha, fp)
        if depth < 0:
            tiles_under.append(item)
        else:
            tiles_front.append(item)
    tiles_under.sort(key=lambda d: d[0])
    tiles_front.sort(key=lambda d: d[0])

    def blit_tiles(lst, front_pass):
        for depth, x, y, tw, th, img, alpha, fp in lst:
            if front_pass and depth > 0.05:
                sw, sh = int(tw * 1.42), int(th * 1.55)
                sh_img = A["tile_shadow"].resize((max(8, sw), max(8, sh)), Image.BILINEAR)
                blit(canvas, sh_img, x - sw / 2, y - sh / 2 + th * 0.16,
                     0.60 * alpha * clamp(depth) * smooth(0.0, 0.35, fp))
            blit(canvas, img, x - tw / 2, y - th / 2, alpha)

    # ---- picture: behind-logo cards, logo with soft halo, front cards ----
    blit_tiles(tiles_under, False)

    ent = clamp((t - 17.48) / 0.46)
    if t >= 17.48:
        eb = ease_out_cubic(ent)
        lp = smooth(17.48, 17.68, t)
        ls = LOGO_SIZE * lerp(0.72, 1.0, eb) * (1.0 + 0.045 * lock_pulse)
        lx, ly = LOGO_CX, LOGO_CY
        halo_sz = int(ls * 2.9)
        halo = A["glow"].resize((halo_sz, halo_sz), Image.BILINEAR)
        halo_a = (0.34 + 0.42 * smooth(17.48, 18.00, t)) * lp + 0.55 * lock_pulse
        blit(canvas, halo, lx - halo_sz / 2, ly - halo_sz / 2, min(1.0, halo_a))
        logo_r = A["logo"].resize((int(round(ls)), int(round(ls))), Image.LANCZOS)
        blit(canvas, logo_r, lx - ls / 2, ly - ls / 2, lp)

    blit_tiles(tiles_front, True)


def render_frame(n, A):
    t = n / FPS
    if t < SCENE_B:
        canvas = A["bg"].copy()
        draw_scene_A(canvas, t, A)
    elif t < 8.54:
        canvas = A["bg"].copy()
        draw_scene_B(canvas, t, A)
    elif t < 13.10:
        canvas = A["bg"].copy()
        draw_scene_C(canvas, t, A)
        if t >= 12.94:
            draw_scene_D(canvas, t, A)
    elif t < SCENE_E:
        canvas = A["bg"].copy()
        draw_scene_D(canvas, t, A)
    else:
        # during 17.5..17.6 D's full video is still fading under; handle transition here
        canvas = A["bg"].copy()
        if t < 17.62:
            zoom = 1.0 + 0.06 * ease_in_out((t - 15.55) / 2.0)
            full = render_hidden_full(A, min(zoom, 1.06))
            blit(canvas, full.convert("RGBA"), 0, 0, 1.0)
            blit(canvas, A["bg_close"], 0, 0, smooth(17.12, 17.60, t))
        draw_scene_E(canvas, t, A)
    return canvas.convert("RGB")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--stills", default="")
    ap.add_argument("--outdir", default=str(WORK / "stills"))
    ap.add_argument("--video", default="")
    ap.add_argument("--start", type=int, default=0)
    ap.add_argument("--end", type=int, default=NFR)
    ap.add_argument("--sheet", default="")
    args = ap.parse_args()
    A = build_assets()
    build_cull_assets(A)
    if args.stills:
        outdir = Path(args.outdir); outdir.mkdir(parents=True, exist_ok=True)
        times = [float(x) for x in args.stills.split(",") if x.strip()]
        ims = []
        for tt in times:
            n = int(round(tt * FPS))
            im = render_frame(n, A)
            p = outdir / f"t{tt:05.2f}.png"
            im.save(p)
            ims.append((tt, im))
            print("still", tt, p)
        if args.sheet:
            cols = 5
            rowsn = math.ceil(len(ims) / cols)
            tw, th = 480, 270
            sheet = Image.new("RGB", (cols * tw, rowsn * th + rowsn * 26), (12, 12, 14))
            d = ImageDraw.Draw(sheet)
            f = ImageFont.truetype(FONT_REG, 16)
            for i, (tt, im) in enumerate(ims):
                c = i % cols; r = i // cols
                thumb = im.resize((tw, th), Image.LANCZOS)
                sheet.paste(thumb, (c * tw, r * (th + 26) + 26))
                d.text((c * tw + 8, r * (th + 26) + 3), f"t={tt:.2f}s  f={int(round(tt*FPS))}", font=f, fill=(230, 226, 218))
            sheet.save(args.sheet)
            print("sheet", args.sheet)
    if args.video:
        out = Path(args.video)
        cmd = ["ffmpeg", "-y", "-f", "rawvideo", "-vcodec", "rawvideo", "-pix_fmt", "rgb24",
               "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-",
               "-vf", "scale=out_color_matrix=bt709:out_range=tv,setsar=1,format=yuv420p",
               "-c:v", "libx264", "-preset", "medium", "-crf", "15", "-profile:v", "high",
               "-x264-params", "colorprim=bt709:transfer=bt709:colormatrix=bt709",
               "-color_range", "tv", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
               "-movflags", "+faststart", str(out)]
        proc = subprocess.Popen(cmd, stdin=subprocess.PIPE)
        for n in range(args.start, args.end):
            im = render_frame(n, A)
            proc.stdin.write(im.tobytes())
            if n % 60 == 0:
                print("frame", n, "/", args.end, flush=True)
        proc.stdin.close()
        rc = proc.wait()
        print("ffmpeg rc", rc, out)
        if rc != 0:
            sys.exit(rc)


if __name__ == "__main__":
    main()
