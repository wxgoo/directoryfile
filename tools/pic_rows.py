"""Where the text and the colour are: a per-row profile of a PNG.

  python tools/pic_rows.py attachments/picture-1.png

For each row of pixels prints how many dark pixels (likely text) and how many
coloured pixels (anything clearly not grey) it has, in bands of 3 rows.
"""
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
    print(f"{path.name}: {w}x{h}")
    band = 3
    for y0 in range(0, h, band):
        dark = 0
        colour = 0
        for y in range(y0, min(y0 + band, h)):
            row = rows[y]
            for x in range(w):
                o = x * bpp
                r, g, b = row[o], row[o + 1], row[o + 2]
                if r < 110 and g < 110 and b < 110:
                    dark += 1
                elif max(r, g, b) - min(r, g, b) > 28:
                    colour += 1
        print(f"  y={y0:4d}..{min(y0 + band, h) - 1:4d}  dark={dark:6d}  colour={colour:6d}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
