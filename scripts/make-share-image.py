#!/usr/bin/env python3
"""Make the website's social share image, website/public/og.jpg (1200x630).

Run from the repo root: python3 scripts/make-share-image.py
Needs Pillow. Uses the logo, Geist SemiBold, and three browser template previews.
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parent.parent
PUBLIC = ROOT / "website" / "public"
FONT = ROOT / "resources" / "fonts" / "Geist-SemiBold.ttf"
OUT = PUBLIC / "og.jpg"

W, H = 1200, 630
SCALE = 2  # draw at 2x, then downsample for smooth edges
BG = (0, 0, 0)
TEXT = (250, 250, 250)
MUTED = (167, 167, 167)
DIM = (111, 111, 111)
ACCENT = (220, 20, 60)
PREVIEWS = ["climb", "arcade"]


def s(v):
    return int(round(v * SCALE))


def font(size):
    return ImageFont.truetype(str(FONT), s(size))


def rounded(im, radius):
    mask = Image.new("L", im.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, *im.size), radius=radius, fill=255)
    out = Image.new("RGBA", im.size)
    out.paste(im, (0, 0), mask)
    return out


def tracked(draw, xy, text, fnt, fill, tracking):
    """Text with letter-spacing in em (negative tightens)."""
    x, y = xy
    for ch in text:
        draw.text((x, y), ch, font=fnt, fill=fill)
        x += draw.textlength(ch, font=fnt) + tracking * fnt.size


def main():
    canvas = Image.new("RGBA", (s(W), s(H)), BG)
    draw = ImageDraw.Draw(canvas)

    # Template previews on the right, staggered, the second running off the edge.
    ph = 520
    pw = round(ph * 762 / 1350)
    x0, gap = 628, 16
    for i, name in enumerate(PREVIEWS):
        im = Image.open(PUBLIC / "create" / "templates" / name / "preview.jpg").convert("RGB")
        im = rounded(im.resize((s(pw), s(ph)), Image.LANCZOS), s(10))
        y = (H - ph) / 2 + (-24 if i == 1 else 24)
        canvas.alpha_composite(im, (s(x0 + i * (pw + gap)), s(y)))

    # Wordmark.
    logo = Image.open(PUBLIC / "logo.png").convert("RGBA").resize((s(48), s(48)), Image.LANCZOS)
    canvas.alpha_composite(logo, (s(64), s(64)))
    tracked(draw, (s(124), s(70)), "Cyclemetry", font(32), TEXT, -0.015)

    # Headline and lines under it.
    tracked(draw, (s(64), s(206)), "Your ride,", font(60), TEXT, -0.025)
    tracked(draw, (s(64), s(276)), "with the numbers.", font(60), TEXT, -0.025)
    sub = font(24)
    draw.text((s(64), s(374)), "Cycling telemetry video overlays", font=sub, fill=MUTED)
    draw.text((s(64), s(408)), "from GPX, FIT, and TCX ride files.", font=sub, fill=MUTED)

    # Footer: one crimson mark, then the plain facts.
    draw.rounded_rectangle((s(64), s(528), s(76), s(540)), radius=s(3), fill=ACCENT)
    draw.text((s(88), s(522)), "Free and open source  ·  macOS, Windows, Linux", font=font(19), fill=DIM)

    canvas.convert("RGB").resize((W, H), Image.LANCZOS).save(OUT, quality=88, optimize=True, progressive=True)
    print(f"wrote {OUT.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
