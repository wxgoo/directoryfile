# Compare a small picture with the same-sized box of a big one.
#
# Usage: python tools/crop_diff.py BIG.png SMALL.png X Y [step]
#   X Y = where the small picture sits inside the big one (as find_crop.py found).
#
# Prints, for each band of rows that holds differences, the x ranges that differ
# and what colour each side has there. Use it to see what a person drew on a crop
# of our own window.

import sys

sys.stdout.reconfigure(encoding="utf-8")
sys.path.insert(0, "tools")

from find_crop import read_png  # noqa: E402


def hexc(row, x, bpp):
    return "#%02X%02X%02X" % (row[x * bpp], row[x * bpp + 1], row[x * bpp + 2])


def main():
    big_path, small_path = sys.argv[1], sys.argv[2]
    ox, oy = int(sys.argv[3]), int(sys.argv[4])
    step = int(sys.argv[5]) if len(sys.argv) > 5 else 3
    bw, bh, bbpp, big = read_png(big_path)
    sw, sh, sbpp, small = read_png(small_path)
    print(f"big {bw}x{bh}, small {sw}x{sh} at x={ox} y={oy}")
    total = 0
    bands = []
    for y in range(0, sh, step):
        row_s = small[y]
        row_b = big[oy + y] if oy + y < bh else None
        runs = []
        run = None
        for x in range(0, sw):
            a = row_s[x * sbpp : x * sbpp + 3]
            b = row_b[(ox + x) * bbpp : (ox + x) * bbpp + 3] if row_b else b"???"
            if a != b:
                total += 1
                if run is None:
                    run = [x, x, a, b]
                else:
                    run[1] = x
                    run[2] = a
                    run[3] = b
            else:
                if run is not None and x - run[1] > 2:
                    runs.append(run)
                    run = None
        if run is not None:
            runs.append(run)
        if runs:
            bands.append((y, runs))
    for y, runs in bands:
        parts = []
        for x0, x1, a, b in runs:
            pa = "#%02X%02X%02X" % (a[0], a[1], a[2])
            pb = "#%02X%02X%02X" % (b[0], b[1], b[2])
            parts.append(f"x{x0}..{x1} {pa}<-{pb}")
        print(f"  row {y}: " + " | ".join(parts))
    print(f"{total} differing pixels sampled (step {step})")


main()
