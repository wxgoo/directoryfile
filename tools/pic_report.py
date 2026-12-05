"""Describe a picture in text: size, main colours, and a coarse colour map.

  python tools/pic_report.py attachments/picture-1.png

Prints
  * the size,
  * the 14 most used colours (rounded to 8 levels per channel) with pixel counts and
    the box they occupy, so a panel or a toolbar can be located,
  * a coarse map: one character per cell, the letter of that cell's most used colour,
    so the layout can be read in a terminal.
"""
import collections
import pathlib
import sys

sys.stdout.reconfigure(encoding="utf-8")

import png_inspect  # noqa: E402


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 1
    path = pathlib.Path(sys.argv[1])
    w, h, bpp, rows = png_inspect.read_png(str(path))
    print(f"{path.name}: {w}x{h}, {bpp} bytes per pixel")

    def quant(r, g, b):
        return (r // 16 * 16, g // 16 * 16, b // 16 * 16)

    counts = collections.Counter()
    boxes = {}
    for y in range(h):
        row = rows[y]
        for x in range(w):
            o = x * bpp
            q = quant(row[o], row[o + 1], row[o + 2])
            counts[q] += 1
            b = boxes.get(q)
            if b is None:
                boxes[q] = [x, y, x, y]
            else:
                if x < b[0]:
                    b[0] = x
                if x > b[2]:
                    b[2] = x
                if y > b[3]:
                    b[3] = y

    top = counts.most_common(14)
    letters = "0123456789abcd"
    legend = {}
    total = w * h
    print("main colours (letter  #rrggbb  pixels  share  box x0,y0..x1,y1):")
    for i, (c, n) in enumerate(top):
        legend[c] = letters[i]
        b = boxes[c]
        print(
            f"  {letters[i]}  #{c[0]:02X}{c[1]:02X}{c[2]:02X}  {n:8d}  {100.0 * n / total:5.1f}%"
            f"  {b[0]},{b[1]}..{b[2]},{b[3]}"
        )

    cell = max(4, w // 150)
    print(f"coarse map, 1 character = {cell}x{cell} pixels (upper case = darker shade):")
    for y0 in range(0, h, cell):
        line = []
        for x0 in range(0, w, cell):
            tally = collections.Counter()
            for y in range(y0, min(y0 + cell, h)):
                row = rows[y]
                for x in range(x0, min(x0 + cell, w)):
                    o = x * bpp
                    tally[quant(row[o], row[o + 1], row[o + 2])] += 1
            best, _ = tally.most_common(1)[0]
            line.append(legend.get(best, "?"))
        print("  " + "".join(line))
    return 0


if __name__ == "__main__":
    sys.exit(main())
