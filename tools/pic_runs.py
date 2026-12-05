"""Colour runs along one row or down one column of a PNG.

  python tools/pic_runs.py attachments/picture-1.png row 12
  python tools/pic_runs.py attachments/picture-1.png col 40

Colours are rounded to 8 levels per channel, so near-identical shades merge.
Runs shorter than `min_len` (default 2) are skipped.
"""
import pathlib
import sys

sys.stdout.reconfigure(encoding="utf-8")

import png_inspect  # noqa: E402


def quant(r, g, b):
    return (r // 16 * 16, g // 16 * 16, b // 16 * 16)


def runs_of(values, min_len):
    out = []
    start = 0
    for i in range(1, len(values) + 1):
        if i == len(values) or values[i] != values[start]:
            if i - start >= min_len:
                out.append((start, i - 1, values[start]))
            start = i
    return out


def main():
    argv = sys.argv[1:]
    if len(argv) < 3:
        print(__doc__)
        return 1
    path = pathlib.Path(argv[0])
    mode = argv[1].lower()
    index = int(argv[2])
    min_len = int(argv[3]) if len(argv) > 3 else 2
    w, h, bpp, rows = png_inspect.read_png(str(path))
    if mode.startswith("row"):
        values = []
        for x in range(w):
            o = x * bpp
            values.append(quant(rows[index][o], rows[index][o + 1], rows[index][o + 2]))
        print(f"{path.name} row y={index} of {h}:")
        for a, b, c in runs_of(values, min_len):
            print(f"  x={a:4d}..{b:4d} ({b - a + 1:4d}px)  #{c[0]:02X}{c[1]:02X}{c[2]:02X}")
    else:
        values = []
        for y in range(h):
            o = index * bpp
            values.append(quant(rows[y][o], rows[y][o + 1], rows[y][o + 2]))
        print(f"{path.name} column x={index} of {w}:")
        for a, b, c in runs_of(values, min_len):
            print(f"  y={a:4d}..{b:4d} ({b - a + 1:4d}px)  #{c[0]:02X}{c[1]:02X}{c[2]:02X}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
