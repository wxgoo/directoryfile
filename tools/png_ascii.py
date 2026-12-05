"""Print part of a PNG as ASCII art, so a terminal can show what a screenshot looks like.

  python tools/png_ascii.py shots/chinese.png 40 95 4          # whole width
  python tools/png_ascii.py shots/chinese.png 40 95 2 0 480    # rows, step, x0, x1

Arguments: file, first row, last row, downsample step, then optional x from/to.
"""
import sys

import png_inspect


def main():
    argv = sys.argv[1:]
    if len(argv) < 3:
        print(__doc__)
        return 1
    path, y0, y1 = argv[0], int(argv[1]), int(argv[2])
    step = int(argv[3]) if len(argv) > 3 else 4
    w, h, bpp, rows = png_inspect.read_png(path)
    x0 = int(argv[4]) if len(argv) > 4 else 0
    x1 = int(argv[5]) if len(argv) > 5 else w
    x1 = min(x1, w)
    print(f"{path} rows {y0}..{y1}, x {x0}..{x1}, 1 character = {step}x{step} pixels")
    for y in range(y0, min(y1, h), step):
        line = []
        for x in range(x0, x1, step):
            hits = 0
            for yy in range(y, min(y + step, h)):
                for xx in range(x, min(x + step, x1)):
                    if png_inspect.ink(xx, yy, bpp, rows, threshold=170):
                        hits += 1
            line.append("#" if hits >= step else ("+" if hits else " "))
        print("".join(line).rstrip())
    return 0


if __name__ == "__main__":
    sys.exit(main())
