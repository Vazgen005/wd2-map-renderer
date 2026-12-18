#!/usr/bin/env python3
"""Compare drawn widths of road-like features between an aligned screenshot
and export (see align_screenshot.py). Every horizontal and vertical scanline
is split into runs of flat-colour classes; for each road class the median run
length and the median width of adjacent dark outline runs are reported.
Usage: measure_widths.py ROTATED EXPORT"""
import statistics
import sys

from PIL import Image

WATER, DARK, WHITE, CREAM, YELLOW, RED, OTHER = range(7)
NAMES = {WHITE: "white road", CREAM: "cream path/pier", YELLOW: "highway", RED: "red band"}


def classify(c):
    r, g, b = c
    if b > 200 and r < 150 and g > 170:
        return WATER
    if r < 150 and g < 150 and b < 150:
        return DARK
    if r > 236 and g > 236 and b > 236:
        return WHITE
    if r > 236 and g > 204 and b > 196:
        return CREAM
    if r > 236 and 200 < g < 240 and b < 170:
        return YELLOW
    if r > 236 and 110 < g < 160 and 100 < b < 140:
        return RED
    return OTHER


def dark_run(line, start, step):
    j = start
    while 0 <= j < len(line) and line[j] == DARK:
        j += step
    return abs(j - start)


def stats(path):
    im = Image.open(path).convert("RGB")
    w, h = im.size
    raw = im.tobytes()
    rows = [[classify(raw[3 * (y * w + x):3 * (y * w + x) + 3]) for x in range(w)] for y in range(h)]
    found = {k: ([], [], []) for k in NAMES}
    for line in rows + [list(c) for c in zip(*rows)]:
        n = len(line)
        start = 0
        for i in range(1, n + 1):
            if i < n and line[i] == line[start]:
                continue
            k = line[start]
            if 6 <= i - start <= 90 and k in found:
                left = dark_run(line, start - 1, -1)
                right = dark_run(line, i, 1)
                if left or right:
                    lengths, l, r = found[k]
                    lengths.append(i - start)
                    l.append(left)
                    r.append(right)
            start = i
    out = {}
    for k, (lengths, left, right) in found.items():
        if lengths:
            out[k] = (len(lengths), statistics.median(lengths), statistics.median([v for v in left if v]),
                      statistics.median([v for v in right if v]), 100.0 * sum(1 for a, b in zip(left, right) if a and b) / len(lengths))
    return out


a, b = stats(sys.argv[1]), stats(sys.argv[2])
print("%-17s %28s %28s" % ("class", "screenshot", "export"))
print("%-17s %28s %28s" % ("", "n  fill  outline   both%", "n  fill  outline   both%"))
for k, name in NAMES.items():
    row = []
    for s in (a, b):
        if k in s:
            n, fill, l, r, both = s[k]
            row.append("%5d %5.1f %4.1f/%4.1f %5.1f" % (n, fill, l, r, both))
        else:
            row.append("%28s" % "-")
    print("%-17s %28s %28s" % (name, row[0], row[1]))
print("(fill = median run length in px; outline = median dark run left/right of it; both% = runs outlined on both sides)")
