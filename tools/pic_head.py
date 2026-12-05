"""Size and colour summary of a PNG, in a few lines.

  python tools/pic_head.py ..\\attachments\\picture-5.png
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
    print(f"{path.name}: {w}x{h}, {bpp} bytes per pixel")
    counts = {}
    for row in rows:
        for x in range(w):
            o = x * bpp
            key = (row[o], row[o + 1], row[o + 2])
            counts[key] = counts.get(key, 0) + 1
    total = w * h
    for (r, g, b), n in sorted(counts.items(), key=lambda kv: -kv[1])[:8]:
        print(f"  #{r:02X}{g:02X}{b:02X}  {n:6d}  {100.0 * n / total:5.1f}%")
    return 0


if __name__ == "__main__":
    sys.exit(main())
