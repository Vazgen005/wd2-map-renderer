#!/usr/bin/env python3
"""Local block matching between an aligned screenshot and export (see
align_screenshot.py): per block, the translation that maximises water-mask IoU.
Reveals whether residuals are a smooth warp (rotation / perspective / stretch)
or local geometry differences.  Usage: local_offsets.py ROTATED EXPORT [block]"""
import sys

import numpy as np
from PIL import Image

S = Image.open(sys.argv[1]).convert("RGB")
E = Image.open(sys.argv[2]).convert("RGB")
B = int(sys.argv[3]) if len(sys.argv) > 3 else 300


def water(im):
    a = np.asarray(im, dtype=np.int16)
    return ((a[..., 2] > 200) & (a[..., 0] < 150) & (a[..., 1] > 170)).astype(np.float32)


s, e = water(S), water(E)
H, W = s.shape
R = 110
print("block size %d, search +-%d px; columns = block centre x" % (B, R))
print("each cell: dx,dy of export relative to screenshot (IoU before -> after); '.' = little water edge in block")
for by in range(B // 2, H - B // 2 + 1, B):
    cells = []
    for bx in range(B // 2, W - B // 2 + 1, B):
        y0, y1, x0, x1 = by - B // 2, by + B // 2, bx - B // 2, bx + B // 2
        sb = s[y0:y1, x0:x1]
        edge = float((sb.sum()) * (1 - sb).sum()) / (B * B)
        best = (0.0, 0, 0)
        base = None
        for dy in range(-R, R + 1, 5):
            for dx in range(-R, R + 1, 5):
                ya, xa = y0 + dy, x0 + dx
                if ya < 0 or xa < 0 or ya + B > H or xa + B > W:
                    continue
                eb = e[ya:ya + B, xa:xa + B]
                iou = float((sb * eb).sum() / max(1.0, ((sb + eb) > 0).sum()))
                if dy == 0 and dx == 0:
                    base = iou
                if iou > best[0]:
                    best = (iou, dx, dy)
        if edge < 0.04 or base is None:
            cells.append("%14s" % ".")
        else:
            cells.append("%3d,%4d %2d->%2d" % (best[1], best[2], round(100 * base), round(100 * best[0])))
    print("y=%4d |%s|" % (by, "|".join(cells)))
