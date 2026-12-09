#!/usr/bin/env python3
"""flokr's README art: the banner, the social card, and the frames the GIFs sit in.

The lockup is read out of src/hello.rs, the same mark and wordmark the
greeting draws, and each terminal cell is turned into shapes: a braille cell
into its dots, a quadrant block into its squares. Every cell wears the colour
the greeting gives it at rest, so the banner and the app cannot drift apart.

Rendering is headless Chrome, for Montserrat and a mono face on the page:

    python3 scripts/demo/brand.py          # writes docs/assets/*.png, scripts/demo/frame-*.png

Set CHROME to the browser binary if it is not where macOS keeps it.
"""
import os
import re
import subprocess
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
CHROME = os.environ.get("CHROME", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")

# The stage, as the design language sets it: pure black, cream ink, hairlines.
STAGE, INK = "#000000", "#ebe6db"
INK_SOFT = "rgba(235,230,219,.56)"
HAIRLINE = "rgba(236,241,255,.14)"
MONO = "'SF Mono', Menlo, 'Fira Code', ui-monospace, monospace"
SANS = "Montserrat, 'Neue Haas Grotesk Display', Inter, system-ui, sans-serif"


def art(name, src):
    body = re.search(r"const %s: &\[&str\] = &\[(.*?)\];" % name, src, re.S).group(1)
    return re.findall(r'"((?:[^"\\]|\\.)*)"', body)


def stops(src):
    body = re.search(r"const STOPS: \[Rgb; 3\] = \[(.*?)\];\n", src, re.S).group(1)
    return [tuple(float(v) for v in m) for m in re.findall(r"\[([\d.]+), ([\d.]+), ([\d.]+)\]", body)]


def beside(left, right, gap):
    """hello.rs's `beside`: two arts on a common baseline."""
    h = max(len(left), len(right))
    lc, rc = max(map(len, left)), max(map(len, right))
    def row(a, i, cols):
        k = i - (h - len(a))
        return (a[k] if k >= 0 else "").ljust(cols)
    return [(row(left, i, lc) + " " * gap + row(right, i, rc)).rstrip() for i in range(h)]


def colour(t, st):
    seg = min(max(t, 0.0), 1.0) * (len(st) - 1)
    i = min(int(seg), len(st) - 2)
    f = seg - i
    a, b = st[i], st[i + 1]
    return "#%02x%02x%02x" % tuple(round(a[k] + (b[k] - a[k]) * f) for k in range(3))


QUADS = {"▘": "a", "▝": "b", "▖": "c", "▗": "d", "▌": "ac", "▐": "bd", "▀": "ab", "▄": "cd",
         "█": "abcd", "▙": "acd", "▛": "abc", "▜": "abd", "▟": "bcd", "▚": "ad", "▞": "bc"}
# Braille dot bits, as (column, row) inside the cell's 2x4 grid.
DOTS = [(0x01, 0, 0), (0x02, 0, 1), (0x04, 0, 2), (0x08, 1, 0), (0x10, 1, 1), (0x20, 1, 2), (0x40, 0, 3), (0x80, 1, 3)]


def lockup_svg():
    src = open(os.path.join(REPO, "src", "hello.rs"), encoding="utf-8").read()
    lines = beside(art("MARK", src), art("WORDMARK", src), int(re.search(r"const LOCKUP_GAP: usize = (\d+);", src).group(1)))
    st = stops(src)
    cols, rows = max(map(len, lines)), len(lines)
    cw, ch = 10, 20
    shapes = []
    for y, line in enumerate(lines):
        for x, c in enumerate(line):
            if c == " ":
                continue
            fill = colour((x / (cols - 1) + y / (rows - 1)) / 2, st)
            if c in QUADS:
                for q in QUADS[c]:
                    qx, qy = "abcd".index(q) % 2, "abcd".index(q) // 2
                    shapes.append(f'<rect x="{x*cw + qx*cw/2:.2f}" y="{y*ch + qy*ch/2:.2f}" width="{cw/2 + .6:.2f}" height="{ch/2 + .6:.2f}" fill="{fill}" shape-rendering="crispEdges"/>')
            elif 0x2800 <= ord(c) <= 0x28FF:
                bits = ord(c) - 0x2800
                for bit, dx, dy in DOTS:
                    if bits & bit:
                        shapes.append(f'<circle cx="{x*cw + (dx + .5)*cw/2:.2f}" cy="{y*ch + (dy + .5)*ch/4:.2f}" r="1.85" fill="{fill}"/>')
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {cols*cw} {rows*ch}" width="100%" style="display:block">{"".join(shapes)}</svg>'


def page(w, h, body):
    return f"""<!doctype html><meta charset="utf-8"><style>
html,body{{margin:0;width:{w}px;height:{h}px;background:{STAGE};overflow:hidden}}
body{{position:relative;color:{INK};font-family:{SANS};-webkit-font-smoothing:antialiased}}
.mono{{position:absolute;font:400 11px/1 {MONO};letter-spacing:.14em;text-transform:uppercase;color:{INK_SOFT};white-space:nowrap}}
.frame{{position:absolute;border:1px solid {HAIRLINE}}}
.tick{{position:absolute;width:5px;height:5px;background:{INK_SOFT}}}
.rule{{position:absolute;height:1px;background:{HAIRLINE}}}
</style><body>{body}</body>"""


def frame(inset, w, h):
    """A hairline frame with a square registration tick on each corner."""
    out = f'<div class="frame" style="left:{inset}px;top:{inset}px;width:{w - 2*inset - 2}px;height:{h - 2*inset - 2}px"></div>'
    for x in (inset - 2, w - inset - 3):
        for y in (inset - 2, h - inset - 3):
            out += f'<div class="tick" style="left:{x}px;top:{y}px"></div>'
    return out


def banner(w, h, lock_w):
    """The README's banner: the mark and the wordmark, centred on the stage,
    and nothing else."""
    lock_h = lock_w * 140 / 460
    return page(w, h, f"""
<div style="position:absolute;left:{round((w - lock_w) / 2)}px;top:{round((h - lock_h) / 2)}px;width:{lock_w}px">{lockup_svg()}</div>
""")


def card(w, h, scale):
    """The social card: the lockup with a statement and the three mappings."""
    s = lambda v: round(v * scale)
    pad, mono = s(44), f"font-size:{max(s(11), 8)}px"
    # The lockup and the statement sit midway between the top labels and the
    # rule, whatever the card's height.
    rule = h - s(76)
    lock_w = s(372)
    lock_h = lock_w * 140 / 460
    lock_top = round((s(36) + s(11) + rule) / 2 - lock_h / 2)
    return page(w, h, f"""
{frame(s(14), w, h)}
<div class="mono" style="{mono};left:{pad}px;top:{s(36)}px">flokr</div>
<div class="mono" style="{mono};right:{pad}px;top:{s(36)}px">tmux · rust · mit</div>
<div style="position:absolute;left:{pad}px;top:{lock_top}px;width:{lock_w}px">{lockup_svg()}</div>
<div style="position:absolute;left:{s(484)}px;top:{lock_top + s(12)}px;font-weight:200;font-size:{s(40)}px;line-height:1.02;letter-spacing:-.03em">
  Every agent.<br><span style="color:{INK_SOFT}">One glance.</span></div>
<div class="rule" style="left:{pad}px;right:{pad}px;top:{rule}px"></div>
<div class="mono" style="{mono};left:{pad}px;top:{h - s(52)}px">01&nbsp;&nbsp;space = session</div>
<div class="mono" style="{mono};left:{s(484)}px;top:{h - s(52)}px">02&nbsp;&nbsp;tab = window</div>
<div class="mono" style="{mono};right:{pad}px;top:{h - s(52)}px">03&nbsp;&nbsp;agent = pane</div>
""")


def gif_frame(w, h, margin, fig, caption):
    """The stage a demo GIF is recorded onto: the terminal sits inside the
    hairline, the labels sit in the margin."""
    return page(w, h, f"""
<div class="frame" style="left:{margin - 1}px;top:{margin - 1}px;width:{w - 2*margin}px;height:{h - 2*margin}px"></div>
<div class="mono" style="left:{margin}px;top:{margin//2 - 5}px">fig. {fig}</div>
<div class="mono" style="right:{margin}px;top:{margin//2 - 5}px">flokr</div>
<div class="mono" style="left:{margin}px;bottom:{margin//2 - 6}px">{caption}</div>
""")


def render(html, w, h, out, dpr):
    with tempfile.NamedTemporaryFile("w", suffix=".html", delete=False, encoding="utf-8") as f:
        f.write(html)
    try:
        subprocess.run([CHROME, "--headless=new", "--disable-gpu", "--hide-scrollbars",
                        f"--force-device-scale-factor={dpr}", f"--window-size={w},{h}",
                        f"--screenshot={out}", "file://" + f.name],
                       check=True, capture_output=True)
    finally:
        os.unlink(f.name)
    print(out)


def main():
    assets = os.path.join(REPO, "docs", "assets")
    os.makedirs(assets, exist_ok=True)
    demo = os.path.join(REPO, "scripts", "demo")
    render(banner(880, 260, 480), 880, 260, os.path.join(assets, "banner.png"), 2)
    render(card(640, 320, 640 / 880), 640, 320, os.path.join(assets, "social.png"), 2)
    # The GIFs: 1440x1000 with a 56px margin, matching the tapes.
    for fig, caption, name in [("01", "two spaces · three agents · one needs you", "hero"),
                               ("02", "four agents on one job · one prompt to all", "swarm")]:
        render(gif_frame(1440, 1000, 56, fig, caption), 1440, 1000, os.path.join(demo, f"frame-{name}.png"), 1)


if __name__ == "__main__":
    sys.exit(main())
