#!/usr/bin/env python3
"""The monitor app's launcher icon (#1755): 51x51 RGBA, the size and style of
orbdata's app icons: a rounded square with a gradient, a white symbol.

recipes/other/vc4d/recipe.toml carries its output as base64. After a change:
    python3 monitor-icon.py display-monitor.png && base64 -w 76 display-monitor.png
and put that between the two ICON lines there."""
import math, struct, sys, zlib
N, SS = 51, 4  # size, supersampling
def rrect(x, y, x0, y0, x1, y1, r):
    cx = min(max(x, x0 + r), x1 - r); cy = min(max(y, y0 + r), y1 - r)
    return (x - cx) ** 2 + (y - cy) ** 2 <= r * r and x0 <= x <= x1 and y0 <= y <= y1
def pixel(x, y):
    # background: rounded square, gradient teal (top) to blue (bottom)
    if not rrect(x, y, 1.5, 1.5, 49.5, 49.5, 11):
        return None
    t = y / N
    bg = (int(38 + (52 - 38) * t), int(196 + (98 - 196) * t), int(214 + (220 - 214) * t))
    white = (255, 255, 255)
    # monitor frame: outer rounded rect minus inner screen
    if rrect(x, y, 9, 11, 42, 34, 3.5) and not rrect(x, y, 12.5, 14.5, 38.5, 30.5, 1.5):
        return white
    # stand: neck and base
    if 23 <= x <= 28 and 34 <= y <= 38.5:
        return white
    if rrect(x, y, 17, 38, 34, 41.5, 1.75):
        return white
    # sun in the screen: disc and eight rays (brightness)
    cx, cy = 25.5, 22.5
    d = math.hypot(x - cx, y - cy)
    if d <= 2.8:
        return white
    if 4.3 <= d <= 6.9:
        a = math.atan2(y - cy, x - cx)
        k = round(a / (math.pi / 4))
        if abs(a - k * math.pi / 4) * d <= 0.8:
            return white
    return bg
rows = []
for py in range(N):
    row = bytearray([0])
    for px in range(N):
        acc = [0, 0, 0, 0]
        for sy in range(SS):
            for sx in range(SS):
                c = pixel(px + (sx + 0.5) / SS, py + (sy + 0.5) / SS)
                if c:
                    acc[0] += c[0]; acc[1] += c[1]; acc[2] += c[2]; acc[3] += 1
        n = acc[3]
        if n:
            row += bytes([acc[0] // n, acc[1] // n, acc[2] // n, 255 * n // (SS * SS)])
        else:
            row += bytes(4)
    rows.append(bytes(row))
def chunk(t, d):
    return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xffffffff)
png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", N, N, 8, 6, 0, 0, 0)) \
    + chunk(b"IDAT", zlib.compress(b"".join(rows), 9)) + chunk(b"IEND", b"")
open(sys.argv[1], "wb").write(png)
