"""Where an exact colour sits in a PNG.

  python tools/find_colour.py shots/now.png FFFFFF
  python tools/find_colour.py shots/now.png C4C4C4 0 400

Prints the count and the box the colour occupies, and, with an x limit, the
leftmost and rightmost column it is found in per 20-row band.
"""
import pathlib
import sys

sys.stdout.reconfigure(encoding="utf-8")

import png_inspect  # noqa: E402


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        return 1
    path = pathlib.Path(sys.argv[1])
    want = sys.argv[2].lstrip("#").upper()
    limit = int(sys.argv[3]) if len(sys.argv) > 3 else 10_000
    r0, g0, b0 = int(want[0:2], 16), int(want[2:4], 16), int(want[4:6], 16)
    w, h, bpp, rows = png_inspect.read_png(str(path))
    count = 0
    box = None
    bands = {}
    for y in range(h):
        row = rows[y]
        for x in range(min(w, limit)):
            o = x * bpp
            if row[o] == r0 and row[o + 1] == g0 and row[o + 2] == b0:
                count += 1
                if box is None:
                    box = [x, y, x, y]
                else:
                    box[0] = min(box[0], x)
                    box[2] = max(box[2], x)
                    box[3] = max(box[3], y)
                b = bands.get(y // 20)
                if b is None:
                    bands[y // 20] = [x, x]
                else:
                    b[0] = min(b[0], x)
                    b[1] = max(b[1], x)
    print(f"{path.name}: #{want} -> {count} pixels")
    if box:
        print(f"  box x={box[0]}..{box[2]}, y={box[1]}..{box[3]}")
        for band in sorted(bands):
            lo, hi = bands[band]
            print(f"  y {band * 20:4d}..{band * 20 + 19:4d}: x={lo}..{hi}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
