"""Exact colours inside one rectangle of a PNG.

  python tools/rect_colours.py shots/now.png 204 110 246 134

Useful for asking "is anything actually drawn in this button?".
"""
import pathlib
import sys

sys.stdout.reconfigure(encoding="utf-8")

import png_inspect  # noqa: E402


def main():
    if len(sys.argv) < 6:
        print(__doc__)
        return 1
    path = pathlib.Path(sys.argv[1])
    x0, y0, x1, y1 = (int(v) for v in sys.argv[2:6])
    w, h, bpp, rows = png_inspect.read_png(str(path))
    counts = {}
    for y in range(max(0, y0), min(h, y1)):
        row = rows[y]
        for x in range(max(0, x0), min(w, x1)):
            o = x * bpp
            key = (row[o], row[o + 1], row[o + 2])
            counts[key] = counts.get(key, 0) + 1
    total = sum(counts.values())
    print(f"{path.name} box x={x0}..{x1 - 1}, y={y0}..{y1 - 1}: {total} pixels")
    for (r, g, b), n in sorted(counts.items(), key=lambda kv: -kv[1])[:12]:
        print(f"  #{r:02X}{g:02X}{b:02X}  {n:5d}  {100.0 * n / max(total, 1):5.1f}%")
    return 0


if __name__ == "__main__":
    sys.exit(main())
