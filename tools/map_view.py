"""Show a PNG as a letter map, one letter per cell, so a terminal can read its layout.

  python tools/map_view.py PICTURE.png [y0 y1 x0 x1 step]

Letters:  W white   . #F0F0F0 window   p #E0E0E0 plate   g #E4E4E4 strip
          e #E9E9E9 content  b blue #3070B0  c pale blue  y amber #E8B34D
          s #C4C4C4 / #D0D0D0 border   # dark ink    ? other

Each cell takes the letter of its most common category, so it shows shapes and
colours rather than only dark text.
"""
import sys

sys.stdout.reconfigure(encoding="utf-8")
sys.path.insert(0, "tools")

import png_inspect  # noqa: E402


def letter(r, g, b):
    if r > 245 and g > 245 and b > 245:
        return "W"
    if r < 70 and g < 70 and b < 70:
        return "#"
    if b > 140 and b > r + 40:
        return "b"
    if r > 200 and g > 130 and g < 200 and b < 130:
        return "y"
    if abs(r - g) < 12 and abs(g - b) < 12:
        if r > 244:
            return "."
        if r > 232:
            return "e"
        if r > 226:
            return "g"
        if r > 214:
            return "p"
        if r > 180:
            return "s"
    return "?"


def main():
    path = sys.argv[1]
    w, h, bpp, rows = png_inspect.read_png(path)
    y0 = int(sys.argv[2]) if len(sys.argv) > 2 else 0
    y1 = int(sys.argv[3]) if len(sys.argv) > 3 else h
    x0 = int(sys.argv[4]) if len(sys.argv) > 4 else 0
    x1 = min(int(sys.argv[5]) if len(sys.argv) > 5 else w, w)
    step = int(sys.argv[6]) if len(sys.argv) > 6 else 4
    print(f"{path}: {w}x{h}; rows {y0}..{y1}, x {x0}..{x1}, 1 letter = {step}x{step} px")
    for y in range(y0, min(y1, h), step):
        line = []
        for x in range(x0, x1, step):
            counts = {}
            for yy in range(y, min(y + step, h)):
                row = rows[yy]
                for xx in range(x, min(x + step, x1)):
                    at = xx * bpp
                    k = letter(row[at], row[at + 1], row[at + 2])
                    counts[k] = counts.get(k, 0) + 1
            best = max(counts, key=lambda k: (counts[k], k != "."))
            line.append(best)
        print("".join(line).rstrip())


main()
