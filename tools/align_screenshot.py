#!/usr/bin/env python3
"""Align a game-map screenshot with a renderer export (numpy + Pillow).

Usage: align_screenshot.py SCREENSHOT TEMPLATE_PNG TEMPLATE_PX_PER_UNIT OUT_PREFIX

TEMPLATE_PNG must be an export of `wd2-map render --bbox=...` at a known
number of pixels per map unit. Both images are classified into water / not
water by their flat colours. A brute-force search over zoom, rotation and
translation maximises the IoU of the water masks (coarse) and refines on the
full-resolution images. Outputs:
  OUT_PREFIX-side.png     rotated screenshot beside the export, same scale
  OUT_PREFIX-overlay.png  red = export water only, blue = screenshot water only
  OUT_PREFIX.txt          solved transform and water IoU
  OUT_PREFIX.txt          solved transform, water IoU, flat-colour pixel counts
Optional argv[5..7]: zoom list, rotation list, y/x zoom-ratio list (default: broad search).
Optional argv[8..9]: geometry.json and "minSourceX,minSourceY" of the export's --bbox;
  then OUT_PREFIX-strokes.png draws the native strokes over the screenshot.
"""
import sys
from collections import Counter

import numpy as np
from PIL import Image

shot = Image.open(sys.argv[1]).convert("RGB")
tmpl = Image.open(sys.argv[2]).convert("RGB")
PX = float(sys.argv[3])
out = sys.argv[4]


def water(im):
    a = np.asarray(im, dtype=np.int16)
    return ((a[..., 2] > 200) & (a[..., 0] < 150) & (a[..., 1] > 170)).astype(np.float32)


def to_img(mask):
    return Image.fromarray((mask * 255).astype(np.uint8))


def small(im, f):
    return np.asarray(im.resize((max(1, round(im.width / f)), max(1, round(im.height / f))), Image.BOX), dtype=np.float32) / 255


def fast_len(n):
    """Smallest 5-smooth length >= n (keeps numpy's FFT out of its slow path)."""
    best, a = None, 1
    while a < 2 * n:
        b = a
        while b < 2 * n:
            c = b
            while c < 2 * n:
                if c >= n and (best is None or c < best):
                    best = c
                c *= 5
            b *= 3
        a *= 2
    return best


TMASK = to_img(water(tmpl))


def template(sx, sy, factor):
    """Water mask of the export at sx, sy px per unit, box-filtered by `factor`."""
    size = (max(1, round(tmpl.width * sx / PX / factor)), max(1, round(tmpl.height * sy / PX / factor)))
    return np.asarray(TMASK.resize(size, Image.BOX), dtype=np.float32) / 255


def evaluate(sx, sy, ang, factor, cache):
    t = template(sx, sy, factor)
    key = (ang, factor)
    if key not in cache:
        cache[key] = small(to_img(water(shot)).rotate(ang, resample=Image.BILINEAR, expand=True, fillcolor=0), factor)
    r = cache[key]
    shape = (fast_len(t.shape[0] + r.shape[0]), fast_len(t.shape[1] + r.shape[1]))
    corr = np.fft.irfft2(np.fft.rfft2(t - t.mean(), shape) * np.conj(np.fft.rfft2(r - r.mean(), shape)), shape)
    iy, ix = np.unravel_index(np.argmax(corr), corr.shape)
    if iy > shape[0] // 2:
        iy -= shape[0]
    if ix > shape[1] // 2:
        ix -= shape[1]
    h, w = r.shape
    if iy < 0 or ix < 0 or iy + h > t.shape[0] or ix + w > t.shape[1]:
        return 0.0, (iy, ix), (t.shape[1], t.shape[0])
    p = t[iy:iy + h, ix:ix + w]
    return float((p * r).sum() / ((p + r) > 0).sum()), (iy, ix), (t.shape[1], t.shape[0])


cache = {}
# Optional argv[5] / argv[6]: comma lists of zooms (px per unit) and rotations (deg).
zooms = [float(v) for v in sys.argv[5].split(",")] if len(sys.argv) > 5 else np.arange(2.0, 2.5, 0.05)
angles = [float(v) for v in sys.argv[6].split(",")] if len(sys.argv) > 6 else list(range(-6, 17))
# Optional argv[7]: y/x zoom ratios (a screenshot may be stretched).
aspects = [float(v) for v in sys.argv[7].split(",")] if len(sys.argv) > 7 else [1.0]
coarse = (0.0, 2.27, 1.0, 0.0)
for s in zooms:
    for aspect in aspects:
        for ang in angles:
            score, _, _ = evaluate(float(s), float(s) * aspect, ang, 8, cache)
            if score > coarse[0]:
                coarse = (score, float(s), aspect, ang)
print("coarse: IoU=%.3f zoom=%.2f px/unit y/x=%.3f rotation=%+g deg" % coarse)
best = coarse
for ds in [-0.03, -0.015, 0.0, 0.015, 0.03]:
    for dk in [-0.01, 0.0, 0.01]:
        for da in [-0.5, 0.0, 0.5]:
            score, _, _ = evaluate(coarse[1] + ds, (coarse[1] + ds) * (coarse[2] + dk), coarse[3] + da, 2, cache)
            if score > best[0]:
                best = (score, coarse[1] + ds, coarse[2] + dk, coarse[3] + da)
score, s, aspect, ang = best
sy = s * aspect
_, shift, _ = evaluate(s, sy, ang, 2, cache)
y, x = shift[0] * 2, shift[1] * 2

# Full-resolution composition at the solved transform, then local refinement.
T = tmpl.resize((round(tmpl.width * s / PX), round(tmpl.height * sy / PX)), Image.LANCZOS)
R = shot.rotate(ang, resample=Image.BICUBIC, expand=True, fillcolor=(0, 0, 0))
a_all, b_all = water(T), water(R)
best_local = (0.0, y, x)
for dy in range(-4, 5):
    for dx in range(-4, 5):
        a = a_all[y + dy:y + dy + R.height, x + dx:x + dx + R.width]
        if a.shape != b_all.shape:
            continue
        v = float((a * b_all).sum() / max(1.0, ((a + b_all) > 0).sum()))
        if v > best_local[0]:
            best_local = (v, y + dy, x + dx)
iou, y, x = best_local
print("refined: water IoU=%.4f zoom=%.3f px/unit y/x=%.3f rotation=%+.1f deg shift=%s" % (iou, s, aspect, ang, (y, x)))

crop = T.crop((x, y, x + R.width, y + R.height))
side = Image.new("RGB", (R.width * 2 + 12, R.height), (20, 20, 20))
side.paste(R, (0, 0))
side.paste(crop, (R.width + 12, 0))
side.save(out + "-side.png")
over = np.zeros(a.shape + (3,), dtype=np.uint8)
a = a_all[y:y + R.height, x:x + R.width]
over[..., 0] = np.where((a > 0) & (b_all == 0), 255, 0)
over[..., 2] = np.where((b_all > 0) & (a == 0), 255, 0)
over[(a > 0) & (b_all > 0)] = 255
Image.fromarray(over).save(out + "-overlay.png")
R.save(out + "-rotated.png")
crop.save(out + "-export.png")
if len(sys.argv) > 8:
    # Optional argv[8]: geometry.json; draw its native strokes over the screenshot.
    import json
    strokes = json.load(open(sys.argv[8]))["strokes"]
    drawn = R.copy()
    pen = Image.new("RGB", drawn.size, (0, 0, 0))
    from PIL import ImageDraw
    d = ImageDraw.Draw(pen)
    # export px = ((-x - min_svg_x) * s, (y - min_y) * sy); min_svg_x/min_y from argv[9] "minX,minY" (source)
    min_x, min_y = (float(v) for v in sys.argv[9].split(","))
    for (ax, ay), (bx, by) in strokes:
        d.line([((-ax + min_x) * s - x, (ay - min_y) * sy - y), ((-bx + min_x) * s - x, (by - min_y) * sy - y)], fill=(255, 0, 255), width=1)
    drawn = Image.composite(pen, drawn, pen.convert("L").point(lambda v: 255 if v else 0))
    drawn.save(out + "-strokes.png")

def _pixels(im):
    raw = im.tobytes()
    return [(raw[i], raw[i + 1], raw[i + 2]) for i in range(0, len(raw), 3)]


names = {(206, 206, 206): "land", (244, 244, 244): "road", (161, 218, 173): "park", (190, 188, 186): "building",
         (250, 226, 144): "highway", (246, 138, 124): "red band", (119, 119, 119): "outline", (164, 164, 164): "landmark",
         (248, 229, 212): "park road / pier", (128, 220, 253): "water plane"}
cs, ce = Counter(_pixels(R)), Counter(_pixels(crop))
total = R.width * R.height
lines = ["%-18s %10s %10s" % ("flat colour", "screenshot", "export")]
for colour, name in names.items():
    lines.append("%-18s %9.2f%% %9.2f%%" % (name, 100.0 * cs.get(colour, 0) / total, 100.0 * ce.get(colour, 0) / total))
sw = sum(n for c, n in cs.items() if c[2] > 200 and c[0] < 150 and c[1] > 170)
ew = sum(n for c, n in ce.items() if c[2] > 200 and c[0] < 150 and c[1] > 170)
lines.append("%-18s %9.2f%% %9.2f%%" % ("water (all)", 100.0 * sw / total, 100.0 * ew / total))
report = "zoom_px_per_unit=%.4f\ny_over_x=%.4f\nrotation_deg=%+.2f\nshift_px=%d,%d\nwater_iou=%.4f\n\n" % (s, aspect, ang, x, y, iou) + "\n".join(lines) + "\n"
with open(out + ".txt", "w") as fh:
    fh.write(report)
print(report)
