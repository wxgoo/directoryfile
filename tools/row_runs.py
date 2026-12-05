"""Print the exact colour runs along one row (or a few rows) of a PNG.

  python tools/row_runs.py PICTURE.png Y [X0 X1] [--rows N]

Runs shorter than 2 pixels are merged into their neighbour, because text
antialiasing would otherwise flood the output. Colours are exact, so this is the
tool to use when pic_report.py's 16-step buckets hide a #F0F0F0 / #E9E9E9
difference.
"""
import sys

sys.stdout.reconfigure(encoding="utf-8")
sys.path.insert(0, "tools")

import png_inspect  # noqa: E402


def runs_of(row, bpp, x0, x1):
    out = []
    for x in range(x0, x1):
        at = x * bpp
        c = (row[at], row[at + 1], row[at + 2])
        if out and out[-1][2] == c:
            out[-1][1] = x
        else:
            out.append([x, x, c])
    merged = []
    for r in out:
        if r[1] - r[0] < 1 and merged:
            merged[-1][1] = r[1]
        else:
            merged.append(r)
    return merged


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    path = args[0]
    ys = [int(args[1])]
    x0 = int(args[2]) if len(args) > 2 else None
    x1 = int(args[3]) if len(args) > 3 else None
    w, h, bpp, rows = png_inspect.read_png(path)
    x0 = 0 if x0 is None else x0
    x1 = w if x1 is None else min(x1, w)
    print(f"{path}: {w}x{h}, rows {ys}, x {x0}..{x1}")
    for y in ys:
        row = rows[y]
        print(f"-- row {y}")
        line = []
        for a, b, c in runs_of(row, bpp, x0, x1):
            line.append(f"x{a}..{b} #{c[0]:02X}{c[1]:02X}{c[2]:02X}({b - a + 1})")
        print("  " + "  ".join(line))


main()
