#!/usr/bin/env python3
"""Small, bounded dump of one stroke-mesh XBG (stdlib only) to identify its
28-byte vertex layout and triangle types."""
import struct
import sys
from collections import Counter

b = open(sys.argv[1], "rb").read()
start = b.index(bytes([0, 0, 0x8A, 7, 0x1C, 0, 0, 0]))
vb = start + 180
size = struct.unpack_from("<I", b, vb - 4)[0]
ib = vb + size
n = struct.unpack_from("<I", b, start + 16)[0]
scale = struct.unpack_from("<f", b, 36)[0]
count = size // 28
print("descriptor words:", [hex(v) for v in struct.unpack_from("<16I", b, start)])
print("vertices", count, "indices", n, "bytes after index buffer", len(b) - (ib + 4 + 2 * n))
print("first 6 vertices, 28 bytes each as i16 x14 (then u8 for the tail):")
for v in range(6):
    o = vb + v * 28
    words = struct.unpack_from("<14h", b, o)
    print("  v%-3d" % v, " ".join("%6d" % w for w in words))
print("field ranges over all vertices (as i16 at byte offsets 0..26 step 2):")
for off in range(0, 28, 2):
    vals = [struct.unpack_from("<h", b, vb + v * 28 + off)[0] for v in range(0, count, 7)]
    print("  +%2d: min %7d max %7d distinct %5d" % (off, min(vals), max(vals), len(set(vals))))
idx = struct.unpack_from("<%dH" % n, b, ib + 4)
V = lambda i: struct.unpack_from("<2h", b, vb + i * 28)
kinds = Counter()
areas = Counter()
for t in range(0, n, 3):
    a, c, d = V(idx[t]), V(idx[t + 1]), V(idx[t + 2])
    k = len({a, c, d})
    kinds[k] += 1
    if k == 3:
        ar = abs((c[0] - a[0]) * (d[1] - a[1]) - (d[0] - a[0]) * (c[1] - a[1])) / 2 * scale * scale
        areas[round(ar)] += 1
print("triangles by number of distinct XY points:", dict(sorted(kinds.items())))
print("3-point triangle areas (map units^2) most common:", areas.most_common(8))
print("first 9 triangles (vertex indices -> XY in map units, plus words at +8..+27 of each vertex):")
for t in range(0, 27, 3):
    row = []
    for i in idx[t:t + 3]:
        x, y = V(i)
        rest = struct.unpack_from("<10h", b, vb + i * 28 + 8)
        row.append("(%7.1f,%7.1f)[%s]" % (x * scale, y * scale, " ".join("%5d" % w for w in rest)))
    print("  ", " ".join(row))
