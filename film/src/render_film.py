"""Pixora README film, third cut — 30 s / 1080p60 (Sakura Drift).

What changed from v2 (original first/second cuts kept in render_v1.py):
  * D now plays a real moving clip, the original procedural "Sakura Drift" demo
    (make_demo_sakura.py), inside the captured video-player chrome.  The chrome peels
    off in 3D, the moving picture becomes full-bleed for a real passage, then returns;
    Save frame lifts the actual frame playing at the click.
  * E keeps the true 3D orbital photo ring, now complete in 4.6 s, then the ring is
    deliberately hidden and the film rests on the Pixora app mark alone.

Capture honesty: chrome captures are still screenshots from Pixora 0.13.0. Playback
clock, progress fill, save-frame shutter, the Sakura Drift demo clip and the closing
ring are original motion treatments staged in the captured UI, not a new screen
recording of the application. See film/README.md.
"""
from __future__ import annotations

import argparse
import math
import sys
from functools import lru_cache
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageEnhance, ImageFilter, ImageFont

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import render_v1 as v1
import make_demo_sakura as sakura
from render_v1 import (W, H, FPS, ACCENT, OFF, WORK, WIN, WSX, WSY,
                       clamp, lerp, ease_out_cubic, ease_in_cubic, ease_in_out,
                       ease_out_back, smooth, blit, rounded_mask, cover_crop,
                       make_rounded, make_headline, draw_headline, ring_sprite,
                       FONT_REG, FONT_SEMI, SCENE_B, SCENE_C, SCENE_D)

DUR = 30.0
NFR = int(round(DUR * FPS))
T_B, T_C, T_D, T_E = 4.375, 8.75, 13.125, 23.75
FOCAL = 1900.0
RING_FOCAL = 2500.0
RING_D, RING_R, RING_H, RING_Y0 = 1750.0, 540.0, 620.0, 490.0
CARD_WW, CARD_WH = 330.0, 186.0
LOGO_E_CY, LOGO_FINAL_CY, LOGO_E_SIZE, LOGO_E_SIZE_FINAL = 496.0, 540.0, 236.0, 248.0
ORBIT_DUR, ORBIT_HIDE_DUR = 4.60, 0.38
N_CARDS = 13
CLICK_T = 21.40


# --------------------------------------------------------------------------- #
# 3D helpers
# --------------------------------------------------------------------------- #
def panel_quad(w, h, cx, cy, yaw=0.0, pitch=0.0, roll=0.0, dz=0.0, f=FOCAL):
    """Project a flat w×h panel centred at (cx, cy) with Y/X/Z rotations and depth."""
    cyw, syw = math.cos(yaw), math.sin(yaw)
    cp, sp = math.cos(pitch), math.sin(pitch)
    cr, sr = math.cos(roll), math.sin(roll)
    out = []
    for lx, ly in ((-w / 2, -h / 2), (w / 2, -h / 2), (w / 2, h / 2), (-w / 2, h / 2)):
        x1 = lx * cyw
        z1 = -lx * syw
        y2 = ly * cp - z1 * sp
        z2 = ly * sp + z1 * cp
        x3 = x1 * cr - y2 * sr
        y3 = x1 * sr + y2 * cr
        den = f + dz + z2
        out.append((cx + f * x3 / den, cy + f * y3 / den))
    return out


def _homography(dst, src):
    rows, rhs = [], []
    for (x, y), (u, v) in zip(dst, src):
        rows.append([x, y, 1, 0, 0, 0, -u * x, -u * y]); rhs.append(u)
        rows.append([0, 0, 0, x, y, 1, -v * x, -v * y]); rhs.append(v)
    try:
        return np.linalg.solve(np.array(rows, np.float64), np.array(rhs, np.float64))
    except np.linalg.LinAlgError:
        return None


def warp_quad(dst, src, quad, alpha=1.0, brightness=1.0, warm=0.0):
    """Composite RGBA src onto RGBA dst, source rectangle -> destination quad."""
    sw, sh = src.size
    xs = [float(p[0]) for p in quad]; ys = [float(p[1]) for p in quad]
    x0 = max(0, int(math.floor(min(xs))) - 1); x1 = min(W, int(math.ceil(max(xs))) + 2)
    y0 = max(0, int(math.floor(min(ys))) - 1); y1 = min(H, int(math.ceil(max(ys))) + 2)
    if x1 - x0 < 2 or y1 - y0 < 2:
        return
    # reject wildly non-convex quads
    area = 0.0
    for i in range(4):
        ax, ay = quad[i]; bx, by = quad[(i + 1) % 4]
        area += ax * by - bx * ay
    if abs(area) < 4 or abs(area) > 4 * W * H * 8:
        return
    h = _homography(quad, [(0, 0), (sw, 0), (sw, sh), (0, sh)])
    if h is None:
        return
    Hm = np.array([[h[0], h[1], h[2]], [h[3], h[4], h[5]], [h[6], h[7], 1.0]])
    # local coords in bbox: (xl + x0, yl + y0)
    T = np.array([[1, 0, x0], [0, 1, y0], [0, 0, 1]], np.float64)
    HL = Hm @ T
    den = HL[2, 2]
    if abs(den) < 1e-12:
        return
    HL = HL / den
    coeffs = (HL[0, 0], HL[0, 1], HL[0, 2], HL[1, 0], HL[1, 1], HL[1, 2], HL[2, 0], HL[2, 1])
    bw, bh = x1 - x0, y1 - y0
    layer = src.transform((bw, bh), Image.Transform.PERSPECTIVE, coeffs, resample=Image.Resampling.BILINEAR)
    if brightness != 1.0 or warm > 0.0:
        r, g, b, a = layer.split()
        rgb = Image.merge("RGB", (r, g, b))
        if brightness != 1.0:
            rgb = ImageEnhance.Brightness(rgb).enhance(brightness)
        if warm > 0.0:
            arr = np.asarray(rgb, np.float32)
            arr[..., 0] = arr[..., 0] * (1 + .10 * warm); arr[..., 1] *= (1 + .03 * warm)
            rgb = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8), "RGB")
        layer = Image.merge("RGBA", (*rgb.split(), a))
    if alpha < 0.999:
        a = layer.getchannel("A").point(lambda v: int(v * alpha))
        layer.putalpha(a)
    dst.alpha_composite(layer, (x0, y0))


def quad_lerp(a, b, e):
    return [(pa[0] + (pb[0] - pa[0]) * e, pa[1] + (pb[1] - pa[1]) * e) for pa, pb in zip(a, b)]


def soft_shadow_under(dst, quad, blur=26, opacity=0.55, dy=26, dx=0):
    """Cheap soft contact shadow: blurred dark rounded panel warped through a quad."""
    xs = [p[0] for p in quad]; ys = [p[1] for p in quad]
    bw = max(8, int(max(xs) - min(xs))); bh = max(8, int(max(ys) - min(ys)))
    sw = min(700, bw); sh = min(420, bh)
    if sw < 8 or sh < 8:
        return
    m = Image.new("L", (sw + 80, sh + 80), 0)
    ImageDraw.Draw(m).rounded_rectangle([40, 40, 40 + sw, 40 + sh], radius=18, fill=255)
    m = m.filter(ImageFilter.GaussianBlur(22))
    shimg = Image.new("RGBA", m.size, (0, 0, 0, 0)); shimg.putalpha(m.point(lambda v: int(v * opacity)))
    # fit the padded shadow quad (approximate; enough for a soft grounding contact)
    q = [(p[0] + dx, p[1] + dy) for p in quad]
    cxm = sum(p[0] for p in q) / 4; cym = sum(p[1] for p in q) / 4
    kw = (sw + 80) / sw; kh = (sh + 80) / sh
    q2 = [(cxm + (p[0] - cxm) * kw, cym + (p[1] - cym) * kh) for p in q]
    warp_quad(dst, shimg, q2, 1.0)


# --------------------------------------------------------------------------- #
# Video-player treatment
# --------------------------------------------------------------------------- #
def _fmt_time(sec):
    return f"{int(sec) // 60:02d}:{int(sec) % 60:02d}"


def _clip_time(t):
    """Clip-local playback time for the D showcase; freezes on the save click."""
    return (0.85 + (min(t, CLICK_T) - T_D)) % sakura.DUR


def playback_sec(t):
    return _clip_time(t)


def clip_crop_rgb(sec, out_w, out_h, out_aspect):
    """A moving clip frame cropped to the viewport aspect and resized."""
    im = sakura.render_at(sec)
    full_aspect = W / H
    if abs(out_aspect - full_aspect) < 1e-4:
        return im.resize((out_w, out_h), Image.Resampling.LANCZOS)
    if out_aspect > full_aspect:
        ch = max(2, int(round(W / out_aspect)))
        cy = (H - ch) // 2
        cropped = im.crop((0, cy, W, cy + ch))
    else:
        cw = max(2, int(round(H * out_aspect)))
        cx = (W - cw) // 2
        cropped = im.crop((cx, 0, cx + cw, H))
    return cropped.resize((out_w, out_h), Image.Resampling.LANCZOS)


@lru_cache(maxsize=4)
def _video_tex_key(fkey):
    sec = fkey / FPS
    src = v1.A["video_src"].copy()
    # the moving demo clip goes into the real captured player viewport (rows 74..805)
    vp = clip_crop_rgb(sec, 1568, 731, 1568 / 731).convert("RGBA")
    src.paste(vp, (0, 74))
    # erase the captured seek row (timecodes, track, knob) and redraw it on the same baseline
    d = ImageDraw.Draw(src)
    # the captured chrome named the old clip; the moving picture is the Sakura Drift demo
    d.rectangle([22, 2, 190, 27], fill=(0, 0, 0))
    d.rectangle([96, 40, 215, 68], fill=(17, 17, 19))
    f_name = ImageFont.truetype(FONT_REG, 12)
    d.text((26, 16), "Sakura Drift.mp4", font=f_name, fill=(221, 221, 224), anchor="lm")
    d.text((101, 54), "Sakura Drift.mp4", font=f_name, fill=(208, 208, 214), anchor="lm")
    x_a, y_a, x_b, y_b = 8, 811, 1558, 842
    bgc = (17, 17, 19)
    d.rectangle([x_a, y_a, x_b, y_b], fill=bgc)
    # supersampled overlay for clean tiny type and round knob
    ss = 3
    R = int(4 * 3)  # rounded region height 30px
    ov = Image.new("RGBA", ((x_b - x_a + 1) * ss, (y_b - y_a + 1) * ss), (0, 0, 0, 0))
    od = ImageDraw.Draw(ov)
    def X(x): return (x - x_a) * ss
    def Y(y): return (y - y_a) * ss
    fnt = ImageFont.truetype(FONT_REG, 14 * ss)
    txt = (168, 168, 174, 255)
    od.text((X(37), Y(826)), _fmt_time(sec), font=fnt, fill=txt, anchor="lm")
    od.text((X(1530), Y(826)), "00:12", font=fnt, fill=txt, anchor="rm")
    ty = Y(826.5)
    od.rounded_rectangle([X(77), ty - 1.5 * ss, X(1490), ty + 1.5 * ss], radius=1.5 * ss, fill=(82, 82, 88, 255))
    kx = 77 + (min(sec, sakura.DUR) / sakura.DUR) * (1490 - 77)
    od.rounded_rectangle([X(77), ty - 1.5 * ss, X(kx), ty + 1.5 * ss], radius=1.5 * ss, fill=(232, 230, 224, 255))
    r = 6.2 * ss
    od.ellipse([X(kx) - r, ty - r, X(kx) + r, ty + r], fill=(24, 24, 27, 255), outline=(232, 230, 224, 255), width=int(2.2 * ss))
    ov = ov.resize((x_b - x_a + 1, y_b - y_a + 1), Image.Resampling.LANCZOS)
    src.paste(ov, (x_a, y_a), ov)
    win = make_rounded(src, 1480, 840, 14)
    return win


def video_tex(sec):
    # Sample at 60 unique source frames per second.  Playback starts at
    # 0.85 s (51 frames), so banker's rounding here used to alternate
    # between skipping a source frame and repeating one.
    return _video_tex_key(int(math.floor(sec * FPS + 0.5 + 1e-6)))


# --------------------------------------------------------------------------- #
# Diorama layers built from the captured sunset frame
# --------------------------------------------------------------------------- #
def _layered_rgba(rgb, alpha, shadow_blur=15, shadow_dy=14, shadow_op=0.62):
    """One RGBA plane with a baked soft drop shadow under its opaque silhouette."""
    a = np.clip(alpha, 0, 1).astype(np.float32)
    mask = Image.fromarray((a * 255).astype(np.uint8), "L")
    if shadow_blur > 0:
        shifted = Image.new("L", (W, H), 0)
        shifted.paste(mask, (0, shadow_dy))
        sb = shifted.filter(ImageFilter.GaussianBlur(shadow_blur))
        s = np.asarray(sb, np.float32) / 255.0 * shadow_op
    else:
        s = np.zeros((H, W), np.float32)
    # never let the baked shadow rim the layer's own anti-aliased silhouette
    s = s * (1 - np.clip(a / 0.72, 0, 1)) ** 1.4
    a_out = a + s * (1 - a)
    denom = np.maximum(a_out, 1e-4)
    col = rgb * (a[..., None] / denom[..., None])
    out = np.zeros((H, W, 4), np.uint8)
    out[..., :3] = np.clip(col, 0, 255).astype(np.uint8)
    out[..., 3] = np.clip(a_out * 255, 0, 255).astype(np.uint8)
    return Image.fromarray(out, "RGBA")


def build_diorama(base_img):
    arr = np.asarray(base_img.convert("RGB"), np.float32)
    R, G, B = arr[..., 0], arr[..., 1], arr[..., 2]
    # sky: warm (R >> B); ridges are cool slate (B > R)
    sky_a = np.clip((R - B + 8.0) / 42.0, 0, 1)
    ridge_union = 1.0 - sky_a
    # near ridge: darkest luminance band; far ridge is the lighter slate above it
    lum = .299 * R + .587 * G + .114 * B
    near_a = np.clip((108.0 - lum) / 16.0, 0, 1) * np.clip((B - 82.0) / 12.0, 0, 1)
    near_a = np.where(sky_a > 0.2, 0.0, near_a)
    # ---------- clean sky plate (extend sky under the ridges) ----------
    sky_rgb = arr.copy()
    first = np.argmax(sky_a < 0.5, axis=0)
    has = (sky_a < 0.5).any(axis=0)
    for x in range(W):
        if not has[x]:
            continue
        yb = int(first[x])
        if yb < 6:
            continue
        y0 = max(2, yb - 2)
        c0 = arr[y0, x].copy()
        cprev = arr[max(0, y0 - 16), x]
        grad = np.clip((c0 - cprev) / 16.0, -0.55, 0.9)
        n = H - yb + 2
        if n > 0:
            rr = np.arange(n, dtype=np.float32)[:, None]
            sky_rgb[yb - 2:H, x] = np.clip(c0 + grad * rr, 0, 255)
    # soften the synthetic area just below boundary so flat bands read as atmosphere
    sky_rgba = np.zeros((H, W, 4), np.uint8)
    sky_rgba[..., :3] = sky_rgb.astype(np.uint8); sky_rgba[..., 3] = 255
    # ---------- far ridge plane ----------
    mean_far = arr[(ridge_union > .9) & (near_a < .1)].mean(axis=0)
    yy = np.arange(H, dtype=np.float32)[:, None, None]
    # clean paper stock: the flat slate tones of the capture without codec blocking
    far_rgb = np.broadcast_to(mean_far, arr.shape).copy()
    far_rgb *= (1.05 - 0.10 * np.clip((yy - 380.0) / 650.0, 0, 1))
    far_a = ridge_union.copy()
    far_layer = _layered_rgba(far_rgb, far_a, 16, 16, .58)
    # ---------- near ridge plane ----------
    mean_near = arr[(near_a > .9) & (sky_a < .1)].mean(axis=0)
    near_rgb = np.broadcast_to(mean_near, arr.shape).copy()
    near_rgb *= (1.045 - 0.085 * np.clip((yy - 640.0) / 420.0, 0, 1))
    near_layer = _layered_rgba(near_rgb, near_a, 12, 10, .60)
    return [Image.fromarray(sky_rgba, "RGBA"), far_layer, near_layer]


def cam_project(pt, cam):
    """pt=(X,Y,Z) world; cam=(tx,ty,tz,yaw,pitch). Camera at origin looks down +Z."""
    X, Y, Z = pt
    tx, ty, tz, yaw, pitch = cam
    x, y, z = X - tx, Y - ty, Z - tz
    cy, sy = math.cos(yaw), math.sin(yaw)
    x1 = x * cy - z * sy
    z1 = x * sy + z * cy
    cp, sp = math.cos(pitch), math.sin(pitch)
    y2 = y * cp - z1 * sp
    z2 = y * sp + z1 * cp
    z2 = max(z2, 1.0)
    return (W / 2 + FOCAL * x1 / z2, H / 2 + FOCAL * y2 / z2)


def diorama_cam(u):
    """Orbit-like push through the sunset; all terms return to 0 at u=0 and u=1."""
    s1, s2 = math.sin(2 * math.pi * u), math.sin(4 * math.pi * u)
    yaw = math.radians(8.6 * s1 + 1.8 * s2)
    pitch = math.radians(-2.0 * s1)
    tx = -128.0 * s1 + 22.0 * s2
    # camera rises on the first sweep: the near ridge drops away from the far
    # ridge, opening the paper-cut gaps instead of covering them
    ty = -54.0 * s1 + 12.0 * s2
    tz = 92.0 * (math.sin(math.pi * u) ** 2)
    return (tx, ty, tz, yaw, pitch)


D2_CAM_A, D2_CAM_B = 16.44, 19.92


def draw_diorama(canvas, t, A):
    s = ease_out_cubic(clamp((t - 16.36) / 0.55))
    u = clamp((t - D2_CAM_A) / (D2_CAM_B - D2_CAM_A))
    # smooth return at the very end so the flattened frame lands cleanly
    cam = diorama_cam(u)
    zs = [lerp(2000.0, 2500.0, s), lerp(2000.0, 1560.0, s), lerp(2000.0, 980.0, s)]
    overscan = 1.0 + 0.48 * s
    for layer, z in zip(A["layers"], zs):
        half_w = (W / 2) * (z / FOCAL) * overscan
        half_h = (H / 2) * (z / FOCAL) * overscan
        quad = [cam_project((sx * half_w, sy * half_h, z), cam) for sx, sy in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        warp_quad(canvas, layer, quad, 1.0)


# --------------------------------------------------------------------------- #
# Ring geometry (shared by D's saved card landing and E)
# --------------------------------------------------------------------------- #
def ring_proj(X, Y, Z):
    Z = max(Z, 1.0)
    return (960.0 + RING_FOCAL * X / Z, RING_Y0 + RING_FOCAL * RING_H * (1.0 / Z - 1.0 / RING_D) + RING_FOCAL * Y / Z)


def ring_card_quad(theta, radius=None, yoff=0.0):
    c, s = math.cos(theta), math.sin(theta)
    rad = RING_R if radius is None else radius
    Z = RING_D - rad * c
    Xc = rad * s
    # right vector tangent to the ring, up vector vertical
    rx, rz = c, s
    pts = []
    for lx, ly in ((-CARD_WW / 2, -CARD_WH / 2), (CARD_WW / 2, -CARD_WH / 2),
                   (CARD_WW / 2, CARD_WH / 2), (-CARD_WW / 2, CARD_WH / 2)):
        pts.append(ring_proj(Xc + lx * rx, ly + yoff, Z + lx * rz))
    return pts


def orbit_angle(t):
    T = ORBIT_DUR
    u = clamp((t - T_E) / T)
    v0, v1 = 3.05, 0.13
    total = T * (v1 + (v0 - v1) / 3.0)
    raw = v1 * T * u + (v0 - v1) * T * (1 - (1 - u) ** 3) / 3.0
    return 2 * math.pi * raw / total


# --------------------------------------------------------------------------- #
# Assets
# --------------------------------------------------------------------------- #
def build_v2_assets():
    A = v1.build_assets()
    v1.build_cull_assets(A)
    v1.A = A
    A["hl_D1"], _ = make_headline([("Play", False, 13.30), ("video.", True, 13.38)])
    A["hl_D2"], _ = make_headline([("Then", False, 14.98), ("just", False, 15.05), ("watch.", True, 15.12)])
    A["hl_D3"], _ = make_headline([("Or", False, 20.46), ("keep", False, 20.52), ("a", False, 20.58), ("frame.", True, 20.65)])
    # The hero saved frame is the moving demo clip at the instant of the save click.
    A["base_full"] = sakura.render_at(_clip_time(CLICK_T)).convert("RGB")
    return A


def build_ring_assets(A):
    R = {}
    # saved frame card — same 16:9 crop as the film's video picture
    card = cover_crop(A["base_full"], 640, 360).convert("RGBA")
    card.putalpha(rounded_mask(640, 360, 26))
    ov = Image.new("RGBA", (640, 360), (0, 0, 0, 0))
    ImageDraw.Draw(ov).rounded_rectangle([1, 1, 638, 358], radius=26, outline=(255, 240, 222, 70), width=2)
    card.alpha_composite(ov)
    R["saved"] = card
    sarr = np.asarray(card, np.float32).copy()
    sarr[..., :3] = sarr[..., :3] * 0.74 + np.array([32, 22, 18], np.float32) * 0.26
    R["saved_back"] = Image.fromarray(np.clip(sarr, 0, 255).astype(np.uint8), "RGBA")
    names = ["Alpine sunrise.jpg", "Astral lake.jpg", "Aurora sky.jpg", "Blue hour peaks.jpg", "City night.jpg",
             "Desert dunes.jpg", "Golden field.jpg", "Minimal shore.jpg", "Misty forest.jpg", "Ocean dusk.jpg",
             "Red canyon.jpg", "Soft dunes.jpg"]
    R["photos"] = []
    for n in names:
        b = cover_crop(A["photos"][n], 640, 360).convert("RGBA")
        b.putalpha(rounded_mask(640, 360, 26))
        ov = Image.new("RGBA", (640, 360), (0, 0, 0, 0))
        ImageDraw.Draw(ov).rounded_rectangle([1, 1, 638, 358], radius=26, outline=(255, 255, 255, 54), width=2)
        b.alpha_composite(ov)
        # back side, dimmer and softer
        arr = np.asarray(b, np.float32).copy()
        arr[..., :3] = arr[..., :3] * 0.74 + np.array([32, 22, 18], np.float32) * 0.26
        dim = Image.fromarray(np.clip(arr, 0, 255).astype(np.uint8), "RGBA")
        R["photos"].append((b, dim))
    # faint ground-projected orbit line, rendered once
    track = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    td = ImageDraw.Draw(track)
    pts = []
    for i in range(361):
        th = math.radians(i)
        pts.append(ring_proj(RING_R * math.sin(th), 0.0, RING_D - RING_R * math.cos(th)))
    td.line(pts, fill=(243, 150, 78, 46), width=3, joint="curve")
    tb = Image.new("RGBA", (W, H), (0, 0, 0, 0))
    tb.putalpha(track.getchannel("A").filter(ImageFilter.GaussianBlur(7)))
    glowline = Image.new("RGBA", (W, H), (243, 126, 56, 0)); glowline.putalpha(tb.getchannel("A").point(lambda v: int(v * .8)))
    R["track_glow"] = glowline
    R["track"] = track
    return R


# --------------------------------------------------------------------------- #
# Opening — the product already in motion
# --------------------------------------------------------------------------- #
def _tile_start_quad(i, tw, th):
    ang = i * (2 * math.pi / 12) + 0.35
    rx, ry = 690.0, 345.0
    cx = 960 + math.cos(ang) * rx * (0.82 + 0.18 * ((i * 5) % 4) / 3.0)
    cy = 500 + math.sin(ang) * ry
    sc = 1.35 + 0.42 * ((i * 7) % 5) / 4.0
    yaw = math.radians((1 if i % 2 else -1) * (22 + (i * 3) % 4 * 9))
    pitch = math.radians((1 if i % 3 else -1) * (14 + (i * 5) % 4 * 7))
    roll = math.radians(((i * 5) % 7 - 3) * 3.2)
    return panel_quad(tw * sc, th * sc, cx, cy, yaw, pitch, roll)


def draw_scene_A2(canvas, t, A):
    ZS, BE = 2.55, T_B - 0.035
    # ----- flying gallery panel (3D) -----
    if t < 1.06:
        e = ease_out_cubic(clamp(t / 0.60))
        yaw = math.radians(-36.0 * (1 - e))
        pitch = math.radians(15.0 * (1 - e))
        roll = math.radians(-3.2 * (1 - e))
        cx = 960 + 70 * (1 - e); cy = (WIN[1] + 420) + 52 * (1 - e)
        w = lerp(1160, 1480, e); h = w * 840 / 1480
        quad = panel_quad(w, h, cx, cy, yaw, pitch, roll, dz=0)
        gs = 1750
        gl = A["glow"].resize((gs, gs), Image.Resampling.BILINEAR)
        blit(canvas, gl, 960 - gs / 2, 530 - gs / 2, 0.62 * (0.55 + 0.45 * e))
        warp_quad(canvas, A["gallery_win"], quad, alpha=clamp(0.72 + e * 0.6))
        # ----- twelve photo cards converge from 3D space -----
        if t < 1.06:
            for i, tile in enumerate(A["tiles"]):
                t0 = 0.0 + 0.012 * i
                dur = 0.64
                u = clamp((t - t0) / dur)
                ei = ease_out_cubic(u)
                tx, ty, tw0, th0 = A["slot_rects_global"][i]
                home = [(tx, ty), (tx + tw0, ty), (tx + tw0, ty + th0), (tx, ty + th0)]
                start = _tile_start_quad(i, tw0, th0)
                q = quad_lerp(start, home, ei)
                alpha = clamp(0.88 + t / 0.10) * (1 - smooth(0.94, 1.06, t))
                if i % 4 == 0:
                    soft_shadow_under(canvas, q, opacity=0.42 * (1 - 0.7 * ei))
                warp_quad(canvas, tile, q, alpha=alpha, brightness=lerp(0.97, 1.0, ei), warm=0.35 * (1 - ei))
    else:
        blit(canvas, A["gallery_win"], WIN[0], WIN[1], 1.0)

    # ----- lift to viewer (same handoff geometry as v1, with depth sway) -----
    if t >= ZS:
        pl = ease_in_out((t - ZS) / (BE - ZS))
        fade = 1 - smooth(0.04, 0.48, pl)
        ve = smooth(0.10, 0.42, pl)
        # backdrop panel dims as the photograph comes forward
        blit(canvas, A["panel_bg"], WIN[0], WIN[1], smooth(0.20, 0.55, pl))
        x0, y0, w0, h0 = 467.3, 262.3, 224.6, 203.9
        x1, y1, w1, h1 = WIN[0], WIN[1] + 74 * WSY, 1263 * WSX, 771 * WSY
        rx = lerp(x0, x1, pl); ry = lerp(y0, y1, pl)
        rw = lerp(w0, w1, pl); rh = lerp(h0, h1, pl)
        s0 = (238.94, 0.0, 1561.06, 1200.0); s1 = (268.0, 214.0, 1531.0, 985.0)
        box = tuple(lerp(a, b, pl) for a, b in zip(s0, s1))
        pw, ph = max(2, int(round(rw))), max(2, int(round(rh)))
        ph_img = A["alpine"].resize((pw, ph), Image.Resampling.LANCZOS, box=box).convert("RGBA")
        # 3D travel: the photo banks toward camera and levels out as it lands
        bx = rx + rw / 2; by = ry + rh / 2
        yaw = math.radians(-15.0 * math.sin(math.pi * pl))
        pitch = math.radians(5.0 * math.sin(math.pi * pl))
        roll = math.radians(2.6 * math.sin(math.pi * pl))
        if pl >= 0.999:
            blit(canvas, ph_img, rx, ry, 1.0)
        else:
            if pl > 0.08:
                soft_shadow_under(canvas, panel_quad(pw, ph, bx, by, yaw, pitch, roll), opacity=0.5 * math.sin(math.pi * pl) + .18)
            # sample the alpine into a rounded card once; slightly rounded corners straighten out at the end
            rad = int(round(lerp(10, 1, pl)))
            if rad > 1:
                ph_img.putalpha(rounded_mask(pw, ph, rad))
            q = panel_quad(pw, ph, bx, by, yaw, pitch, roll)
            warp_quad(canvas, ph_img, q, 1.0, brightness=lerp(0.94, 1.0, pl))
        # orange outline travelling with the lifting card (visible only early)
        if pl < 0.55:
            rimg = ring_sprite(rw, rh, max(2, int(round(lerp(10, 0, pl)))), 3.0, ACCENT)
            blit(canvas, rimg, rx - 6, ry - 6, 1 - smooth(0.08, 0.42, pl))

    # ----- cursor, click and selection ring (from the real gallery capture's coordinates) -----
    if 1.05 <= t < ZS + 0.14:
        card_x = WIN[0] + 262 * WSX; card_y = WIN[1] + 80 * WSY
        card_w = 238 * WSX; card_h = 240 * WSY
        tc_x = card_x + card_w / 2; tc_y = card_y + card_h / 2
        p_c = ease_in_out((t - 1.22) / 0.94)
        if t >= 1.22:
            cx = lerp(1260, tc_x - 8, p_c); cy = lerp(840, tc_y + 6, p_c)
        else:
            cx, cy = 1260, 840
        cur = A["cursor"]
        press = 0.0
        if 2.18 <= t <= 2.34:
            press = math.sin(clamp((t - 2.18) / 0.16) * math.pi)
        if 2.20 <= t <= 2.50:
            rp = (t - 2.20) / 0.30
            rr = 10 + 34 * ease_out_cubic(rp)
            ripple = Image.new("RGBA", (int(rr * 2 + 8), int(rr * 2 + 8)), (0, 0, 0, 0))
            ImageDraw.Draw(ripple).ellipse([4, 4, int(rr * 2 + 4), int(rr * 2 + 4)], outline=ACCENT + (int(220 * (1 - rp) ** 1.2),), width=3)
            blit(canvas, ripple, cx - rr - 4, cy - rr - 4, 1.0)
        cs = cur.resize((int(round(cur.width * (1 - 0.14 * press))), int(round(cur.height * (1 - 0.14 * press)))), Image.Resampling.LANCZOS)
        cur_a = smooth(1.08, 1.24, t) * (1 - smooth(2.52, 2.64, t))
        blit(canvas, cs, cx - 3, cy - 3, cur_a)
        if t >= 2.20:
            ra = smooth(2.20, 2.30, t) * (1 - smooth(2.56, 2.68, t))
            pop = 1 + 0.06 * (1 - ease_out_cubic(clamp((t - 2.20) / 0.18))) + 0.015 * math.sin(max(0.0, t - 2.36) * 14)
            ring = ring_sprite(card_w, card_h, 12, 3.0, ACCENT)
            blit(canvas, ring, card_x + card_w / 2 - ring.width * pop / 2, card_y + card_h / 2 - ring.height * pop / 2, ra)

    # ----- logo -> top-left lockup -----
    if t < 0.90:
        mv = ease_in_out((t - 0.10) / 0.66)
        cx = lerp(960, 88, mv); cy = lerp(468, 70, mv)
        appear = ease_out_cubic(clamp(t / 0.12))
        scale = 0.9 + 0.1 * appear
        sz = max(4, int(round(lerp(224, 40, mv) * scale)))
        logo_r = A["logo"].resize((sz, sz), Image.Resampling.LANCZOS)
        ga = (1 - mv) * 0.9 * appear
        if ga > 0.01:
            gls = int(780 * (0.75 + 0.25 * (1 - mv)))
            gl = A["glow"].resize((gls, gls), Image.Resampling.BILINEAR)
            blit(canvas, gl, cx - gl.width / 2, cy - gl.height / 2, ga)
        blit(canvas, logo_r, cx - sz / 2, cy - sz / 2, appear)
        wa = smooth(0.50, 0.82, t)
        if wa > 0:
            sp, x, y = A["brand_word"]
            blit(canvas, sp, x + (1 - ease_out_cubic(wa)) * -8, y, wa)
    else:
        blit(canvas, A["logo_small"], 68, 50, 1.0)
        sp, x, y = A["brand_word"]
        blit(canvas, sp, x, y, 1.0)

    if t >= 0.68:
        draw_headline(canvas, A["hl_A"], t, exit_start=3.72, exit_dur=0.16)


# --------------------------------------------------------------------------- #
# Video hero (D)
# --------------------------------------------------------------------------- #
R0, RDUR = 15.80, 0.56          # controls leave
RB0, RBDUR = 20.00, 0.56        # controls come home
SAVED_HERO = 1040.0, 585.0      # 16:9 hero card size while floating


def _window_sway(t):
    s = smooth(14.02, 14.50, t) * (1 - smooth(15.05, 15.56, t))
    u = clamp((t - 14.02) / (15.56 - 14.02))
    return math.radians(7.2) * s * math.sin(2 * math.pi * u), math.radians(2.1) * s * math.sin(2 * math.pi * u), math.radians(0.6) * s * math.sin(math.pi * u)


def _draw_player_window(canvas, t, A, R, alpha=1.0, yaw=0.0, pitch=0.0, roll=0.0, cx=960.0, cy=564.0, w=1480.0, h=840.0):
    """Full window (picture + chrome) as one textured panel."""
    tex = video_tex(playback_sec(t))
    quad = panel_quad(w, h, cx, cy, yaw, pitch, roll)
    if abs(yaw) + abs(pitch) + abs(roll) < 1e-4 and w == 1480.0 and alpha >= .999:
        blit(canvas, tex, WIN[0], WIN[1], 1.0)
    else:
        soft_shadow_under(canvas, quad, opacity=0.55 * alpha)
        warp_quad(canvas, tex, quad, alpha)


def _draw_player_parts(canvas, t, A, r, line_alpha=1.0):
    """Live window as three layers. r=0 home; r=1 fully peeled to full-bleed."""
    e = ease_in_out(r)
    # picture: home rect -> full frame
    home = [(WIN[0], WIN[1] + 70), (WIN[0] + 1480, WIN[1] + 70), (WIN[0] + 1480, WIN[1] + 760), (WIN[0], WIN[1] + 760)]
    full = [(0, 0), (W, 0), (W, H), (0, H)]
    # slight dimensional arc: midpoint breathes outward
    q = quad_lerp(home, full, e)
    mid = math.sin(math.pi * e) * 26
    q = [(x, y + (mid if y < H / 2 else -mid) * (0 if e > .98 else 1)) for x, y in q]
    if e >= 0.999:
        full = sakura.render_at(playback_sec(t)).convert("RGBA")
        blit(canvas, full, 0, 0, 1.0)
    else:
        # The viewport opens from a 2.145:1 zoom crop toward the clip's native 16:9.
        # The texture is rendered at the intermediate crop and then perspective-mapped.
        aspect = lerp(1480.0 / 690.0, W / H, e)
        vp = clip_crop_rgb(playback_sec(t), 1480, 690, aspect).convert("RGBA")
        warp_quad(canvas, vp, q, 1.0)
    if r >= 0.999:
        return
    # top / bottom chrome fly out of the picture plane in 3D
    tex = video_tex(playback_sec(t)).crop((0, 0, 1480, 840))
    top = tex.crop((0, 0, 1480, 70)); bottom = tex.crop((0, 760, 1480, 840))
    ta = max(0.0, 1.0 - r) ** 1.5
    # top strip: home centre (960, 184+35=219); rises, tilts top edge toward camera, comes closer
    qtop = panel_quad(1480, 70, 960, 219 - 170 * e, yaw=math.radians(-6 * e), pitch=math.radians(58 * e), roll=math.radians(-2 * e), dz=-420 * e)
    qbot = panel_quad(1480, 80, 960, 184 + 760 + 40 + 190 * e, yaw=math.radians(5 * e), pitch=math.radians(-52 * e), roll=math.radians(2.2 * e), dz=-360 * e)
    warp_quad(canvas, top, qtop, alpha=ta)
    warp_quad(canvas, bottom, qbot, alpha=ta)


def saved_card_quad(t):
    """Saved sunset card choreography: pop out, hero tumble, lock into front ring slot."""
    hero_w, hero_h = SAVED_HERO
    front = ring_card_quad(0.0)
    # stage 1: pop out of the player towards camera
    r = clamp((t - CLICK_T) / 0.56)
    ep = ease_out_cubic(r)
    w = lerp(150.0, hero_w, ep)
    h = w * 9 / 16
    cy = lerp(599.0, 526.0, ep)
    yaw = math.radians(-30.0 * (1 - ep)); pitch = math.radians(9.0 * (1 - ep)); roll = math.radians(-4.5 * (1 - ep))
    dz = -120.0 * (1 - ep)
    # stage 2: showroom turn
    s = clamp((t - (CLICK_T + 0.56)) / 0.99)
    if s > 0:
        yaw += math.radians(-22.0 * math.sin(math.pi * s) - 4.0 * math.sin(2 * math.pi * s))
        pitch += math.radians(3.4 * math.sin(math.pi * s))
        roll += math.radians(1.6 * math.sin(math.pi * s))
        cy += -18.0 * math.sin(math.pi * s)
    q = panel_quad(w, h, 960.0, cy, yaw, pitch, roll, dz=dz)
    # stage 3: lock into the ring's front slot
    f = clamp((t - 22.95) / (T_E - 22.95))
    ef = ease_in_out(f)
    q = quad_lerp(q, front, ef)
    return q, clamp(r / 0.12) * (1 if f < 1 else 1)


def draw_scene_D_v2(canvas, t, A, D):
    # ---------- 1. windowed player, landed or landing in 3D ----------
    if t < R0:
        tau = t - T_D
        land = ease_out_cubic(clamp(tau / 0.54))
        yaw = math.radians(-30.0 * (1 - land)); pitch = math.radians(15.0 * (1 - land)); roll = math.radians(-4.0 * (1 - land))
        cx = lerp(1110.0, 960.0, land); cy = lerp(650.0, 564.0, land)
        w = lerp(1010.0, 1480.0, land); h = w * 840 / 1480
        syaw, spitch, sroll = _window_sway(t)
        # entrance depth: slightly nearer while moving; settle exactly on the captured rect
        if tau < 0.54:
            gs = 1800
            gl = A["glow"].resize((gs, gs), Image.Resampling.BILINEAR)
            blit(canvas, gl, 960 - gs / 2, 540 - gs / 2, 0.56 * land)
            _draw_player_window(canvas, t, A, D, 1.0, yaw + syaw, pitch + spitch, roll + sroll, cx, cy, w, h)
        else:
            if syaw + spitch + sroll > 1e-4:
                # stay with the real capture; add a soft warm spill on the dark stage
                blit(canvas, A["glow"].resize((1700, 1700), Image.Resampling.BILINEAR), 960 - 850, 530 - 850, 0.22)
                _draw_player_window(canvas, t, A, D, 1.0, syaw, spitch, sroll)
            else:
                _draw_player_window(canvas, t, A, D, 1.0, 0, 0, 0)
        draw_headline(canvas, A["hl_D1"], t, exit_start=14.68, exit_dur=0.16)
        draw_headline(canvas, A["hl_D2"], t, exit_start=15.69, exit_dur=0.15)
        return

    # ---------- 2. chrome peels away, picture fills the frame ----------
    if t < 16.36:
        r = clamp((t - R0) / RDUR)
        _draw_player_parts(canvas, t, A, r)
        draw_headline(canvas, A["hl_D2"], t, exit_start=15.69, exit_dur=0.15)
        return

    # ---------- 3. full-bleed: the demo clip plays as a real motion passage ----------
    if t < RB0:
        frame = sakura.render_at(playback_sec(t)).convert("RGBA")
        blit(canvas, frame, 0, 0, 1.0)
        return

    # ---------- 4. chrome returns; picture goes back into the window ----------
    if t < CLICK_T - 0.02:
        r = 1.0 - ease_in_out(clamp((t - RB0) / RBDUR))
        _draw_player_parts(canvas, t, A, r)
        if t >= RB0 + RBDUR - 0.02:
            # once home, use the exact resampled capture (pixel-clean)
            pass
        _d_cursor(canvas, t, A, D)
        draw_headline(canvas, A["hl_D3"], t, exit_start=21.29, exit_dur=0.15)
        return

    # ---------- 5. save-frame click → the frame lifts out as a card ----------
    # the settled player recedes and warms down as the still comes forward
    win_a = 1.0 - smooth(CLICK_T + 0.03, CLICK_T + 0.52, t)
    if win_a > 0.002:
        _draw_player_window(canvas, t, A, D, win_a, 0, 0, 0)
    _d_cursor(canvas, t, A, D)
    if t < CLICK_T:
        draw_headline(canvas, A["hl_D3"], t, exit_start=21.29, exit_dur=0.15)

    # stronger closing glow as the dark stage takes over
    cross = smooth(CLICK_T + 0.15, CLICK_T + 0.72, t)
    if cross > 0:
        blit(canvas, A["bg_close"], 0, 0, cross)
    # shutter ring at the real save-frame control, then a thin warm rim on the picture
    dt = t - CLICK_T
    if 0 <= dt <= 0.38:
        rp = dt / 0.38
        rr = 12 + 42 * ease_out_cubic(rp)
        a = int(235 * (1 - rp) ** 1.3)
        x, y = _save_btn(A)
        rip = Image.new("RGBA", (int(rr * 2 + 8), int(rr * 2 + 8)), (0, 0, 0, 0))
        ImageDraw.Draw(rip).ellipse([4, 4, int(rr * 2 + 4), int(rr * 2 + 4)], outline=(255, 196, 116, a), width=3)
        blit(canvas, rip, x - rr - 4, y - rr - 4, 1.0)
    if 0 <= dt <= 0.34:
        fa = (1 - dt / 0.34) ** 1.4
        fl = Image.new("RGBA", (W, H), (255, 232, 204, 0))
        fa_img = Image.new("L", (W, H), 0)
        ImageDraw.Draw(fa_img).rounded_rectangle([WIN[0] + 3, WIN[1] + 73, WIN[0] + 1477, WIN[1] + 757], radius=6, outline=255, width=4)
        fa_img = fa_img.filter(ImageFilter.GaussianBlur(1.2))
        fl.putalpha(fa_img.point(lambda v: int(v * fa * 0.85)))
        blit(canvas, fl, 0, 0, 1.0)
    # the saved card
    if t >= CLICK_T and t <= T_E + 0.02:
        q, a = saved_card_quad(t)
        # warm halo behind the hero card; fades as it nests into the ring
        f = clamp((t - 22.95) / (T_E - 22.95))
        hw = 1500 * (1 - 0.68 * ease_in_out(f))
        halo = A["glow"].resize((int(hw), int(hw * .72)), Image.Resampling.BILINEAR)
        blit(canvas, halo, 960 - halo.width / 2, 528 - halo.height / 2, 0.62 * (1 - .45 * f))
        # the blurred contact shadow ramps in only once the card has real mass
        qw = max(p[0] for p in q) - min(p[0] for p in q)
        grow = clamp((qw - 360.0) / 360.0)
        soft_shadow_under(canvas, q, opacity=0.55 * (1 - .5 * f) * grow, dy=30 + 20 * f)
        card = D["saved"]
        if f > 0.35:
            # remove baked transparent rounding mismatch by simple crossfade in brightness
            pass
        warp_quad(canvas, card, q, a)
    # small brand stays present on the dark stage
    if t > CLICK_T + 0.15:
        ba = smooth(CLICK_T + 0.15, CLICK_T + 0.55, t)
        blit(canvas, A["logo_small"], 68, 50, ba)
        sp, x, y = A["brand_word"]
        blit(canvas, sp, x, y, ba)


def _save_btn(A):
    # source capture pixel (1225, 867) of the 1568×890 frame mapped into the window rect
    return WIN[0] + 1225 * WSX, WIN[1] + 867 * WSY


def _d_cursor(canvas, t, A, D):
    if t < 20.94 or t > CLICK_T + 0.55:
        return
    tx, ty = _save_btn(A)
    start = (1110.0, 760.0)
    p = ease_in_out(clamp((t - 20.94) / 0.44))
    cx = lerp(start[0], tx - 2, p); cy = lerp(start[1], ty - 2, p)
    press = 0.0
    if CLICK_T - 0.02 <= t <= CLICK_T + 0.16:
        press = math.sin(clamp((t - (CLICK_T - 0.02)) / 0.18) * math.pi)
    a = smooth(20.94, 21.04, t) * (1 - smooth(CLICK_T + 0.35, CLICK_T + 0.55, t))
    cur = A["cursor"]
    cs = cur.resize((int(round(cur.width * (1 - 0.13 * press))), int(round(cur.height * (1 - 0.13 * press)))), Image.Resampling.LANCZOS)
    # dark halo keeps the cursor readable on bright sunset corner
    halo = Image.new("RGBA", cs.size, (0, 0, 0, 0))
    blit(canvas, cs, cx - 3, cy - 3, a)


# --------------------------------------------------------------------------- #
# Finale — true 3D orbital photo ring (E)
# --------------------------------------------------------------------------- #
def draw_scene_E_v2(canvas, t, A, D):
    lp = smooth(T_E - 0.04, T_E + 0.20, t)
    orbit_done = T_E + ORBIT_DUR
    hide = ease_in_out(clamp((t - orbit_done) / ORBIT_HIDE_DUR))
    rest = 1.0 - hide
    breathe = 0.04 * math.sin(max(0.0, t - T_E) * 1.7) * smooth(T_E + 0.8, T_E + 1.5, t)
    # a wide warm pool seats the ring; it draws inward as the ring rests, leaving the mark
    hs = lerp(2300.0, 1500.0, hide)
    halo_bg = A["glow"].resize((int(hs), int(hs)), Image.Resampling.BILINEAR)
    pool_cy = lerp(565.0, LOGO_FINAL_CY, hide)
    blit(canvas, halo_bg, 960 - halo_bg.width / 2, pool_cy - halo_bg.height / 2,
         (0.42 + breathe) * lp * (1.0 - 0.26 * hide))
    theta0 = orbit_angle(t)
    # the complete ring has made its full turn, then quietly recedes into the light
    if rest > 0.002:
        cards = [(0, D["saved"], D["saved_back"])] + [(i + 1, D["photos"][i][0], D["photos"][i][1]) for i in range(12)]
        items = []
        for i, front_tex, back_tex in cards:
            th = theta0 + i * (2 * math.pi / N_CARDS)
            # the saved frame is already in its seat; its neighbors fan outward
            # from behind it into the complete ring in the first half second
            if i == 0:
                rad, yo = RING_R, 0.0
            else:
                ev = ease_out_cubic(clamp((t - T_E - 0.02) / 0.68))
                rad = RING_R * lerp(0.075, 1.0, ev)
                yo = 195.0 * (1 - ev)
            rad *= 1.0 + 0.055 * hide
            c = math.cos(th)
            zc = RING_D - rad * c
            q = ring_card_quad(th, rad, yo)
            items.append((zc, i, th, q, front_tex, back_tex, c))
        items.sort(key=lambda it: -it[0])  # far first
        for zc, i, th, q, front_tex, back_tex, fr in items:
            if fr >= 0:  # facing camera
                bright = lerp(0.74, 1.0, (fr + 0.25) / 1.25)
                bright = clamp(bright, 0.7, 1.0)
                soft_shadow_under(canvas, q, opacity=(0.40 + 0.15 * clamp(fr)) * rest, dy=16, blur=22)
                warp_quad(canvas, front_tex, q, rest, brightness=bright, warm=0.25 * clamp(fr))
            else:
                # back of a print: mirrored, dimmed, slightly hazy
                bright = lerp(0.95, 0.80, clamp(-fr))
                back = back_tex.transpose(Image.Transpose.FLIP_LEFT_RIGHT)
                warp_quad(canvas, back, q, rest, brightness=bright, warm=0.06 * clamp(-fr))
    # logo and its halo sit on the optical axis; it drifts to true centre once alone
    pop = ease_out_cubic(clamp((t - T_E) / 0.46))
    elastic = 1.0 + 0.035 * math.exp(-max(0.0, t - T_E - 0.28) * 5.5) * math.sin(max(0.0, t - T_E - 0.28) * 18.0)
    grow = lerp(1.0, LOGO_E_SIZE_FINAL / LOGO_E_SIZE, hide)
    ls = LOGO_E_SIZE * lerp(0.55, 1.0, pop) * elastic * grow
    logo_cy = lerp(LOGO_E_CY, LOGO_FINAL_CY, hide)
    halo = A["glow"].resize((int(ls * 3.5), int(ls * 3.5)), Image.Resampling.BILINEAR)
    blit(canvas, halo, 960 - halo.width / 2, logo_cy - halo.height / 2, (0.56 + breathe) * lp)
    logo_r = A["logo"].resize((int(round(ls)), int(round(ls))), Image.Resampling.LANCZOS)
    blit(canvas, logo_r, 960 - ls / 2, logo_cy - ls / 2, lp)
    # overflow warmth at the beat: soft flash settling quickly
    if 0 <= t - T_E < 0.5:
        q = 1 - (t - T_E) / 0.5
        gs = 1900
        gl = A["glow"].resize((gs, gs), Image.Resampling.BILINEAR)
        blit(canvas, gl, 960 - gs / 2, 565 - gs / 2, 0.38 * q * q)


# --------------------------------------------------------------------------- #
# Frame
# --------------------------------------------------------------------------- #
_D = {}


def render_frame(n, A):
    global _D
    if not _D:
        _D = build_ring_assets(A)
    t = n / FPS
    canvas = A["bg"].copy()
    if t < T_B:
        draw_scene_A2(canvas, t, A)
    elif t < T_C:
        v1.draw_scene_B(canvas, t, A)
    elif t < T_D:
        v1.draw_scene_C(canvas, t, A)
    elif t < T_E:
        # dark stage crossfade into the closing background as the card comes forward
        draw_scene_D_v2(canvas, t, A, _D)
    else:
        draw_scene_E_v2(canvas, t, A, _D)
    return canvas.convert("RGB")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--stills", default="")
    ap.add_argument("--outdir", default=str(WORK / "stills2"))
    ap.add_argument("--video", default="")
    ap.add_argument("--start", type=int, default=0)
    ap.add_argument("--end", type=int, default=NFR)
    ap.add_argument("--sheet", default="")
    args = ap.parse_args()
    A = build_v2_assets()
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
            print("still", tt, p, flush=True)
        if args.sheet:
            cols = 4
            rowsn = math.ceil(len(ims) / cols)
            tw, th = 480, 270
            sheet = Image.new("RGB", (cols * tw, rowsn * (th + 26)), (12, 12, 14))
            d = ImageDraw.Draw(sheet)
            f = ImageFont.truetype(FONT_REG, 16)
            for i, (tt, im) in enumerate(ims):
                c = i % cols; r = i // cols
                thumb = im.resize((tw, th), Image.Resampling.LANCZOS)
                sheet.paste(thumb, (c * tw, r * (th + 26) + 26))
                d.text((c * tw + 8, r * (th + 26) + 3), f"t={tt:.2f}s  f={int(round(tt * FPS))}", font=f, fill=(230, 226, 218))
            sheet.save(args.sheet)
            print("sheet", args.sheet)
        return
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
        t0 = time.time()
        for n in range(args.start, args.end):
            im = render_frame(n, A)
            proc.stdin.write(im.tobytes())
            if n % 60 == 0:
                print("frame", n, "/", args.end, f"{time.time()-t0:.1f}s", flush=True)
        proc.stdin.close()
        rc = proc.wait()
        print("ffmpeg rc", rc, out)
        if rc != 0:
            sys.exit(rc)


if __name__ == "__main__":
    import subprocess, time
    main()
