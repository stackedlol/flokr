#!/usr/bin/env python3
"""Resolve a letterspaced word onto braille cells, then close the gaps.

  squeeze.py GRAY_RAW SRC_W SRC_H ROWS THRESHOLD GAP_DOTS

Rendering the word letterspaced keeps each glyph at its natural width instead
of letting a connected script collapse into its neighbours; squeezing the blank
dot columns back down to GAP_DOTS afterwards sets the spacing independently of
whatever the space glyph happened to be.
"""
import sys

raw, w, h = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
rows, thr, gap = int(sys.argv[4]), float(sys.argv[5]), int(sys.argv[6])
d = open(raw, "rb").read()

xs, ys = [], []
for y in range(h):
    row = d[y * w:(y + 1) * w]
    if max(row) > 40:
        ys.append(y)
        xs.append(next(x for x, v in enumerate(row) if v > 40))
        xs.append(w - 1 - next(x for x, v in enumerate(reversed(row)) if v > 40))
x0, x1, y0, y1 = min(xs), max(xs), min(ys), max(ys)
bw, bh = x1 - x0 + 1, y1 - y0 + 1

dot_rows = rows * 4
# A cell is 2 dots wide, 4 tall, and twice as tall as wide, so dots are square:
# sample horizontally at the same pitch as vertically.
dot_cols = max(1, round(bw / (bh / dot_rows)))

def on(dx, dy):
    sx0 = x0 + int(dx * bw / dot_cols); sx1 = max(sx0 + 1, x0 + int((dx + 1) * bw / dot_cols))
    sy0 = y0 + int(dy * bh / dot_rows); sy1 = max(sy0 + 1, y0 + int((dy + 1) * bh / dot_rows))
    tot = n = 0
    for y in range(sy0, sy1):
        seg = d[y * w + sx0:y * w + sx1]
        tot += sum(seg); n += len(seg)
    return bool(n and tot / n > thr)

grid = [[on(x, y) for y in range(dot_rows)] for x in range(dot_cols)]

# Close every run of blank columns down to `gap`.
out, blanks = [], 0
for col in grid:
    if any(col):
        if out and blanks:
            out.extend([[False] * dot_rows] * min(blanks, gap))
        blanks = 0
        out.append(col)
    else:
        blanks += 1

BITS = [(0, 0, 0x01), (0, 1, 0x02), (0, 2, 0x04), (0, 3, 0x40),
        (1, 0, 0x08), (1, 1, 0x10), (1, 2, 0x20), (1, 3, 0x80)]
cols = (len(out) + 1) // 2
lines = []
for r in range(rows):
    line = []
    for c in range(cols):
        v = 0
        for ddx, ddy, bit in BITS:
            x, y = c * 2 + ddx, r * 4 + ddy
            if x < len(out) and out[x][y]:
                v |= bit
        line.append(chr(0x2800 + v))
    lines.append("".join(line))
print(f"# {cols} cols x {rows} rows (from {dot_cols} dot cols)", file=sys.stderr)
print("\n".join(lines))
