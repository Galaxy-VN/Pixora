"""Regenerates assets/logo.png and assets/pixora.ico (needs Pillow + numpy).

Style: "soft depth" (whisper-soft gradient, faint gloss, matte noise) on a warm earthy palette.
"""
from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

HERE = Path(__file__).parent
S = 2048  # drawn at 2x of the 1024 design grid, downsampled for clean edges
K = S / 1024

SIENNA_TOP, SIENNA_BOTTOM = (233, 137, 88), (190, 84, 58)
CREAM, PEACH = (255, 247, 236), (246, 214, 190)
TEAL_TOP, TEAL_BOTTOM, TEAL_HILL = (52, 120, 113), (28, 78, 74), (124, 178, 160)
AMBER = (246, 178, 90)


def u(v):
    return round(v * K)


def squircle_mask(margin, n=5.0):
    # superellipse |x|^n + |y|^n <= 1: the modern app-icon silhouette
    r = (S - 2 * u(margin)) / 2
    g = (np.arange(S) - (S - 1) / 2) / r
    inside = np.abs(g)[None, :] ** n + np.abs(g)[:, None] ** n <= 1
    return Image.fromarray((inside * 255).astype(np.uint8), "L")


def vertical(top, bottom, size=S):
    t = np.linspace(0, 1, size)[:, None, None]
    rgb = np.array(top) + (np.array(bottom) - np.array(top)) * t
    rgb = np.repeat(rgb, size, axis=1).astype(np.uint8)
    return Image.fromarray(rgb, "RGB").convert("RGBA")


def rounded(box, radius):
    m = Image.new("L", (S, S), 0)
    ImageDraw.Draw(m).rounded_rectangle([u(v) for v in box], u(radius), fill=255)
    return m


def shadow(mask, dy, blur, alpha):
    layer = Image.new("RGBA", (S, S), (60, 20, 10, 0))
    layer.putalpha(mask.point(lambda a: a * alpha // 255))
    moved = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    moved.paste(layer, (0, u(dy)))
    return moved.filter(ImageFilter.GaussianBlur(u(blur)))


def photo_card(box, frame, radius):
    """Cream card with a teal landscape (sun + hill) inside; returns (rgba, outer mask)."""
    outer = rounded(box, radius)
    inner_box = (box[0] + frame, box[1] + frame, box[2] - frame, box[3] - frame)
    inner = rounded(inner_box, radius - frame * 0.6)
    card = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    card.paste(CREAM + (255,), (0, 0), outer)
    scene = vertical(TEAL_TOP, TEAL_BOTTOM)
    d = ImageDraw.Draw(scene)
    x0, y0, x1, y1 = inner_box
    w, h = x1 - x0, y1 - y0
    cx, cy, r = x0 + w * 0.70, y0 + h * 0.32, h * 0.15
    d.ellipse([u(cx - r), u(cy - r), u(cx + r), u(cy + r)], fill=AMBER)
    hill = [(x0 - 10, y1 + 10), (x0 - 10, y0 + h * 0.78)]
    hill += [(x0 + w * t / 40, y0 + h * (0.78 - 0.30 * np.sin(np.pi * t / 40) ** 2)) for t in range(41)]
    hill += [(x1 + 10, y0 + h * 0.62), (x1 + 10, y1 + 10)]
    d.polygon([(u(x), u(y)) for x, y in hill], fill=TEAL_HILL)
    card.paste(scene, (0, 0), inner)
    return card, outer


def render(detailed):
    base = squircle_mask(36)
    icon = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    bg = vertical(SIENNA_TOP, SIENNA_BOTTOM)
    if detailed:  # matte grain; dropped at tiny sizes where it only adds mud
        grain = np.random.default_rng(7).normal(0, 5, (S, S, 1))
        bg = Image.fromarray(np.clip(np.asarray(bg, float)[..., :3] + grain, 0, 255).astype(np.uint8)).convert("RGBA")
    icon.paste(bg, (0, 0), base)

    # faint top gloss
    gloss = Image.new("RGBA", (S, S), (255, 255, 255, 0))
    fade = np.clip(1 - np.linspace(0, 1, S) / 0.55, 0, 1) ** 2 * 46
    gloss.putalpha(Image.fromarray(np.repeat(fade[:, None], S, axis=1).astype(np.uint8), "L"))
    icon.paste(Image.alpha_composite(icon, gloss), (0, 0), base)

    if detailed:
        back = Image.new("RGBA", (S, S), PEACH + (255,))
        back.putalpha(rounded((272, 282, 812, 702), 70))
        back = back.rotate(10, resample=Image.BICUBIC, center=(u(542), u(492)))
        icon.alpha_composite(shadow(back.getchannel("A"), 14, 24, 70))
        icon.alpha_composite(back)
        box, frame, radius = (232, 332, 792, 772), 34, 72
    else:
        box, frame, radius = (168, 248, 856, 776), 58, 96
    front, front_mask = photo_card(box, frame, radius)
    icon.alpha_composite(shadow(front_mask, 22, 30, 110))
    icon.alpha_composite(front)
    return icon.resize((1024, 1024), Image.LANCZOS)


full, simple = render(True), render(False)
full.resize((512, 512), Image.LANCZOS).save(HERE / "logo.png")
# Pillow only resizes from the last appended frame, so supply every size; tiny ones use the simple mark.
frames = [(simple if s <= 24 else full).resize((s, s), Image.LANCZOS) for s in (256, 128, 64, 48, 32, 24, 16)]
frames[0].save(HERE / "pixora.ico", sizes=[f.size for f in frames], append_images=frames[1:])
