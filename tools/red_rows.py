"""Where the red pixels are, band by band, in a PNG.

Red text shows as a few thin bands; red icons or a coloured panel show as a tall block.

  python tools/red_rows.py shots/before-scrollfix.png
"""
import sys

import png_inspect


def main():
    argv = sys.argv[1:]
    if not argv:
        print(__doc__)
        return 1
    path = argv[0]
    w, h, bpp, rows = png_inspect.read_png(path)
    per_row = []
    for y in range(h):
        row = rows[y]
        c = 0
        for x in range(w):
            o = x * bpp
            r, g, b = row[o], row[o + 1], row[o + 2]
            if r > 140 and g < 110 and b < 110 and r - max(g, b) > 60:
                c += 1
        per_row.append(c)
    band = 10
    for y0 in range(0, h, band):
        total = sum(per_row[y0 : y0 + band])
        if total:
            xs = []
            for y in range(y0, min(y0 + band, h)):
                row = rows[y]
                for x in range(w):
                    o = x * bpp
                    r, g, b = row[o], row[o + 1], row[o + 2]
                    if r > 140 and g < 110 and b < 110 and r - max(g, b) > 60:
                        xs.append(x)
            print(f"  y={y0}..{min(y0 + band, h) - 1}: {total} px, x={min(xs)}..{max(xs)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
