#!/usr/bin/env python3
"""Resolve a rendered word onto braille cells (2x4 dots each).

  braille.py GRAY_RAW SRC_W SRC_H ROWS CELL_RATIO THRESHOLD

Same idea as .pi/bin/dotword.py, but each character cell carries its own 2x4
dot grid instead of a single on/off mark, which is how the hamr wordmark in
.pi/extensions/pi-header.ts is built.

This produced WORDMARK in src/config.rs. To redo it (new name, different face):

  # 1. cut the Black face out of the collection -- drawtext cannot address a
  #    face inside a .ttc, and fontconfig's style= silently falls back to Sans
  ttc-extract.py /System/Library/Fonts/Supplemental/SnellRoundhand.ttc /tmp/faces

  # 2. set the word white on black, big, letterspaced. The spacing matters:
  #    without it three rows of braille is too few dots per letter and the
  #    script collapses into mush.
  ffmpeg -f lavfi -i "color=c=black:s=8000x2400" -vf \
    "drawtext=fontfile=/tmp/faces/SnellRoundhand-Black.ttf\
     :text='f l o k r':fontsize=1100:x=200:y=400:fontcolor=white,format=gray" \
    -frames:v 1 -f rawvideo /tmp/w.raw

  # 3. resolve onto braille cells (CELL_RATIO 2.0 matches a terminal cell)
  braille.py /tmp/w.raw 8000 2400 3 2.0 30
"""
import sys

raw, w, h = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
rows, ratio, thr = int(sys.argv[4]), float(sys.argv[5]), float(sys.argv[6])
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

# Each cell is 2 dots wide and 4 tall; a cell is `ratio` times taller than wide.
dot_rows = rows * 4
cell_h = bh / rows
cell_w = cell_h / ratio
cols = max(1, round(bw / cell_w))
dot_cols = cols * 2

def on(dx, dy):
    sx0 = x0 + int(dx * bw / dot_cols); sx1 = max(sx0 + 1, x0 + int((dx + 1) * bw / dot_cols))
    sy0 = y0 + int(dy * bh / dot_rows); sy1 = max(sy0 + 1, y0 + int((dy + 1) * bh / dot_rows))
    tot = n = 0
    for y in range(sy0, sy1):
        seg = d[y * w + sx0:y * w + sx1]
        tot += sum(seg); n += len(seg)
    return n and tot / n > thr

BITS = [(0, 0, 0x01), (0, 1, 0x02), (0, 2, 0x04), (0, 3, 0x40),
        (1, 0, 0x08), (1, 1, 0x10), (1, 2, 0x20), (1, 3, 0x80)]

lines = []
for r in range(rows):
    line = []
    for c in range(cols):
        v = 0
        for ddx, ddy, bit in BITS:
            if on(c * 2 + ddx, r * 4 + ddy):
                v |= bit
        line.append(chr(0x2800 + v))
    lines.append("".join(line).rstrip())
while lines and not lines[0].strip(): lines.pop(0)
while lines and not lines[-1].strip(): lines.pop()
print(f"# {cols} cols x {len(lines)} rows (bbox {bw}x{bh})", file=sys.stderr)
print("\n".join(lines))
