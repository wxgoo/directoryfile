"""Find the separate marks in a small picture and show each one as ASCII.

  python tools/pic_groups.py FILE y0 y1 [threshold]

Columns are grouped wherever a dark pixel stands and a gap of at least two empty
columns separates it from the next. Each group is printed as a tiny picture, so
an icon can be recognised from its shape.
"""
import pathlib
import sys

sys.stdout.reconfigure(encoding="utf-8")

import png_inspect  # noqa: E402


def main():
    if len(sys.argv) < 4:
        print(__doc__)
        return 1
    path = pathlib.Path(sys.argv[1])
    y0 = int(sys.argv[2])
    y1 = int(sys.argv[3])
    limit = int(sys.argv[4]) if len(sys.argv) > 4 else 140
    w, h, bpp, rows = png_inspect.read_png(str(path))
    y1 = min(y1, h)
    dark = []
    for y in range(y0, y1):
        row = rows[y]
        line = []
        for x in range(w):
            o = x * bpp
            lum = (row[o] * 299 + row[o + 1] * 587 + row[o + 2] * 114) // 1000
            line.append(lum < limit)
        dark.append(line)
    cols = [any(dark[r][x] for r in range(y1 - y0)) for x in range(w)]
    groups = []
    start = None
    gap = 0
    for x in range(w):
        if cols[x]:
            if start is None:
                start = x
            gap = 0
        elif start is not None:
            gap += 1
            if gap >= 2:
                groups.append((start, x - gap))
                start = None
    if start is not None:
        groups.append((start, w - 1))
    print(f"{path.name}: {w}x{h}, {len(groups)} mark(s) in rows {y0}..{y1 - 1}")
    for i, (a, b) in enumerate(groups):
        print(f"\n-- mark {i + 1}: x={a}..{b} ({b - a + 1} px wide)")
        for r in range(y1 - y0):
            seg = "".join("#" if dark[r][x] else "." for x in range(a, b + 1))
            if "#" in seg:
                print(f"   {y0 + r:3d} {seg}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
