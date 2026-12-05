"""Show the runs of ink along one row of a PNG, to locate things horizontally.

  python tools/png_ascii.py ... is for pictures; this is for numbers.
  python tools/png_runs.py shots/chinese.png 50
"""
import sys

import png_inspect


def main():
    argv = sys.argv[1:]
    if len(argv) < 2:
        print(__doc__)
        return 1
    path, y = argv[0], int(argv[1])
    threshold = int(argv[2]) if len(argv) > 2 else 170
    w, h, bpp, rows = png_inspect.read_png(path)
    runs = []
    start = None
    for x in range(w):
        dark = png_inspect.ink(x, y, bpp, rows, threshold=threshold)
        if dark and start is None:
            start = x
        elif not dark and start is not None:
            runs.append((start, x - 1))
            start = None
    if start is not None:
        runs.append((start, w - 1))
    print(f"{path} row {y}: {len(runs)} runs of ink")
    for a, b in runs[:60]:
        print(f"  x={a}..{b} ({b - a + 1}px)")
    if len(runs) > 60:
        print(f"  ... {len(runs) - 60} more")
    return 0


if __name__ == "__main__":
    sys.exit(main())
