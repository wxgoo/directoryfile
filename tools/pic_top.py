"""The most common exact colours in a PNG (default 40).

  python tools/pic_top.py ..\\attachments\\picture-5.png 40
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
    n = int(sys.argv[2]) if len(sys.argv) > 2 else 40
    w, h, bpp, rows = png_inspect.read_png(str(path))
    counts = {}
    for row in rows:
        for x in range(w):
            o = x * bpp
            key = (row[o], row[o + 1], row[o + 2])
            counts[key] = counts.get(key, 0) + 1
    total = w * h
    print(f"{path.name}: {w}x{h}, {len(counts)} distinct colours")
    for (r, g, b), c in sorted(counts.items(), key=lambda kv: -kv[1])[:n]:
        print(f"  #{r:02X}{g:02X}{b:02X}  {c:6d}  {100.0 * c / total:5.2f}%")
    return 0


if __name__ == "__main__":
    sys.exit(main())
