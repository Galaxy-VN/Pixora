"""Regenerates assets/logo.png, assets/pixora.ico, assets/file-image.ico, assets/file-video.ico,
assets/installer-small.png and assets/installer-wizard.png (needs Pillow + numpy).

Style: "soft depth" dark charcoal tile, white photo frame with a Rust-orange scene and a warm glow.
"""
from pathlib import Path

import numpy as np
from PIL import Image, ImageChops, ImageDraw, ImageFilter

HERE = Path(__file__).parent
S = 2048  # drawn at 2x of the 1024 design grid, downsampled for clean edges
K = S / 1024

TILE_TOP, TILE_BOTTOM = (46, 46, 52), (11, 11, 13)
FRAME, FRAME_INSIDE = (244, 244, 245), (18, 18, 21)
ORANGE_LIGHT, ORANGE_DARK, GLOW = (255, 164, 90), (238, 90, 20), (255, 122, 46)


def u(v):
    return round(v * K)


def squircle_mask(margin, n=5.0):
    # superellipse |x|^n + |y|^n <= 1: the modern app-icon silhouette
    r = (S - 2 * u(margin)) / 2
    g = (np.arange(S) - (S - 1) / 2) / r
    inside = np.abs(g)[None, :] ** n + np.abs(g)[:, None] ** n <= 1
    return Image.fromarray((inside * 255).astype(np.uint8), "L")


def vertical(top, bottom, y0=0, y1=1024):
    """Full-canvas vertical gradient running from design-grid row y0 to y1."""
    t = np.clip((np.arange(S) - u(y0)) / max(u(y1) - u(y0), 1), 0, 1)[:, None, None]
    rgb = np.array(top) + (np.array(bottom) - np.array(top)) * t
    return Image.fromarray(np.repeat(rgb, S, axis=1).astype(np.uint8), "RGB").convert("RGBA")


def rounded(box, radius):
    m = Image.new("L", (S, S), 0)
    ImageDraw.Draw(m).rounded_rectangle([u(v) for v in box], u(radius), fill=255)
    return m


def faded(mask, alpha):
    return mask.point(lambda a: a * alpha // 255)


def shadow(mask, dy, blur, alpha):
    layer = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    layer.putalpha(faded(mask, alpha))
    moved = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    moved.paste(layer, (0, u(dy)))
    return moved.filter(ImageFilter.GaussianBlur(u(blur)))


def glow(cx, cy, radius, alpha):
    y, x = np.mgrid[0:S, 0:S]
    d = np.hypot(x - u(cx), y - u(cy)) / u(radius)
    a = (np.clip(1 - d, 0, 1) ** 2 * alpha).astype(np.uint8)
    layer = Image.new("RGBA", (S, S), GLOW + (0,))
    layer.putalpha(Image.fromarray(a, "L"))
    return layer


def photo_card(box, frame, radius):
    """White frame around a dark photo with an orange sun and mountains; returns (rgba, outer mask)."""
    outer = rounded(box, radius)
    x0, y0, x1, y1 = box[0] + frame, box[1] + frame, box[2] - frame, box[3] - frame
    inner = rounded((x0, y0, x1, y1), radius - frame * 0.6)
    card = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    card.paste(FRAME + (255,), (0, 0), outer)
    card.paste(FRAME_INSIDE + (255,), (0, 0), inner)

    w, h = x1 - x0, y1 - y0
    shapes = Image.new("L", (S, S), 0)
    d = ImageDraw.Draw(shapes)
    cx, cy, r = x0 + w * 0.72, y0 + h * 0.30, h * 0.14
    d.ellipse([u(cx - r), u(cy - r), u(cx + r), u(cy + r)], fill=255)
    peaks = [(x0 - 10, y1 + 10), (x0 - 10, y0 + h * 0.80), (x0 + w * 0.34, y0 + h * 0.40),
             (x0 + w * 0.58, y0 + h * 0.70), (x0 + w * 0.76, y0 + h * 0.54), (x1 + 10, y0 + h * 0.84),
             (x1 + 10, y1 + 10)]
    d.polygon([(u(x), u(y)) for x, y in peaks], fill=255)
    orange = vertical(ORANGE_LIGHT, ORANGE_DARK, y0, y1)
    card.paste(orange, (0, 0), ImageChops.multiply(shapes, inner))
    return card, outer


def render(detailed):
    base = squircle_mask(36)
    icon = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    bg = vertical(TILE_TOP, TILE_BOTTOM)
    if detailed:  # matte grain; dropped at tiny sizes where it only adds mud
        grain = np.random.default_rng(7).normal(0, 3.5, (S, S, 1))
        bg = Image.fromarray(np.clip(np.asarray(bg, float)[..., :3] + grain, 0, 255).astype(np.uint8)).convert("RGBA")
    icon.paste(bg, (0, 0), base)

    # soft depth: faint light rim along the top edge, warm glow behind the glyph
    rim = ImageChops.subtract(base, ImageChops.offset(base, 0, u(5))).filter(ImageFilter.GaussianBlur(u(2)))
    icon.paste((255, 255, 255, 255), (0, 0), faded(rim, 70))
    icon.paste(Image.alpha_composite(icon, glow(512, 560, 480, 210 if detailed else 150)), (0, 0), base)

    if detailed:
        back = Image.new("RGBA", (S, S), (0, 0, 0, 0))
        ring = ImageChops.subtract(rounded((272, 282, 812, 702), 70), rounded((294, 304, 790, 680), 50))
        back.paste(ORANGE_DARK + (255,), (0, 0), faded(ring, 200))
        back = back.rotate(10, resample=Image.BICUBIC, center=(u(542), u(492)))
        icon.alpha_composite(back)
        box, frame, radius = (232, 332, 792, 772), 34, 72
    else:
        box, frame, radius = (168, 248, 856, 776), 60, 96
    front, front_mask = photo_card(box, frame, radius)
    icon.alpha_composite(shadow(front_mask, 22, 30, 130))
    icon.alpha_composite(front)
    return icon.resize((1024, 1024), Image.LANCZOS)


def file_icon(kind, detailed):
    """Dark document with a folded corner and an orange photo or play glyph."""
    page = rounded((176, 56, 848, 968), 64)
    ImageDraw.Draw(page).polygon([(u(680), u(56)), (u(848), u(56)), (u(848), u(224))], fill=0)
    icon = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    icon.paste(vertical(TILE_TOP, TILE_BOTTOM, 56, 968), (0, 0), page)
    fold = Image.new("L", (S, S), 0)
    ImageDraw.Draw(fold).polygon(
        [(u(680), u(56)), (u(680), u(224)), (u(848), u(224))], fill=255
    )
    icon.paste((74, 74, 82, 255), (0, 0), fold)

    if detailed:
        rim = ImageChops.subtract(page, ImageChops.offset(page, 0, u(5))).filter(
            ImageFilter.GaussianBlur(u(2))
        )
        icon.paste((255, 255, 255, 255), (0, 0), faded(rim, 70))
        icon.paste(Image.alpha_composite(icon, glow(512, 640, 380, 170)), (0, 0), page)

    if detailed:
        box, frame, radius = (256, 452, 768, 836), 34, 56
    else:
        box, frame, radius = (216, 400, 808, 880), 56, 80
    outer = rounded(box, radius)
    icon.alpha_composite(shadow(outer, 16, 24, 120))
    if kind == "image":
        card, _ = photo_card(box, frame, radius)
        icon.alpha_composite(card)
    else:
        icon.paste(FRAME + (255,), (0, 0), outer)
        x0, y0, x1, y1 = box[0] + frame, box[1] + frame, box[2] - frame, box[3] - frame
        inner = rounded((x0, y0, x1, y1), radius - frame * 0.6)
        icon.paste(FRAME_INSIDE + (255,), (0, 0), inner)
        w, h = x1 - x0, y1 - y0
        cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
        play = Image.new("L", (S, S), 0)
        ImageDraw.Draw(play).polygon(
            [
                (u(cx - 0.16 * w), u(cy - 0.22 * h)),
                (u(cx - 0.16 * w), u(cy + 0.22 * h)),
                (u(cx + 0.2 * w), u(cy)),
            ],
            fill=255,
        )
        icon.paste(vertical(ORANGE_LIGHT, ORANGE_DARK, y0, y1), (0, 0), play)
    return icon.resize((1024, 1024), Image.LANCZOS)


full, simple = render(True), render(False)
full.resize((512, 512), Image.LANCZOS).save(HERE / "logo.png")
# Pillow only resizes from the last appended frame, so supply every size; tiny ones use the simple mark.
frames = [(simple if s <= 24 else full).resize((s, s), Image.LANCZOS) for s in (256, 128, 64, 48, 32, 24, 16)]
frames[0].save(HERE / "pixora.ico", sizes=[f.size for f in frames], append_images=frames[1:])

full.resize((124, 124), Image.LANCZOS).save(HERE / "installer-small.png")
W, H = 430, 824
top, bottom = np.array(TILE_TOP, float), np.array(TILE_BOTTOM, float)
t = np.linspace(0, 1, H)[:, None, None]
rgb = (top + (bottom - top) * t).repeat(W, axis=1).astype(np.uint8)
wizard = Image.fromarray(rgb, "RGB").convert("RGBA")
y, x = np.mgrid[0:H, 0:W]
d = np.hypot(x - 215, y - 330) / 300
alpha = (np.clip(1 - d, 0, 1) ** 2 * 150).astype(np.uint8)
glow_layer = Image.new("RGBA", (W, H), GLOW + (0,))
glow_layer.putalpha(Image.fromarray(alpha, "L"))
wizard = Image.alpha_composite(wizard, glow_layer)
wizard.alpha_composite(full.resize((240, 240), Image.LANCZOS), ((430 - 240) // 2, 210))
wizard.save(HERE / "installer-wizard.png")

for kind in ("image", "video"):
    detailed_icon, simple_icon = file_icon(kind, True), file_icon(kind, False)
    frames = [
        (simple_icon if s <= 24 else detailed_icon).resize((s, s), Image.LANCZOS)
        for s in (256, 128, 64, 48, 32, 24, 16)
    ]
    frames[0].save(
        HERE / f"file-{kind}.ico",
        sizes=[f.size for f in frames],
        append_images=frames[1:],
    )
