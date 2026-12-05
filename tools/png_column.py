"""Print the colour of one column down a PNG, as bands, to find panel boundaries.

  python tools/png_column.py shots/chinese.png 1 0 260
"""
import sys

import png_inspect


def main():
    argv = sys.argv[1:]
    if len(argv) < 2:
        print(__doc__)
        return 1
    path, x = argv[0], int(argv[1])
    y0 = int(argv[2]) if len(argv) > 2 else 0
    y1 = int(argv[3]) if len(argv) > 3 else 200
    w, h, bpp, rows = png_inspect.read_png(path)
    prev = None
    for y in range(y0, min(y1, h)):
        o = x * bpp
        c = (rows[y][o], rows[y][o + 1], rows[y][o + 2])
        if c != prev:
            print(f"  y={y}: #{c[0]:02X}{c[1]:02X}{c[2]:02X}")
            prev = c
    return 0


if __name__ == "__main__":
    sys.exit(main())
