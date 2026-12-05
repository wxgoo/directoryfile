"""Count the strongly red pixels in a PNG and where they are.

egui draws its "widget id clash" warning as red text inside the window, so a picture
with no red pixels has no such warning on it.

  python tools/find_red.py shots/now.png
  python tools/find_red.py --skip-traffic-lights shots/theme-sage.png

Kept as a compatibility flag: a retired macOS theme drew red/yellow/green
window buttons in the top-left corner. No current theme draws red decorations,
so no theme needs the flag any more.
"""
import sys

import png_inspect

# Legacy region for the retired macOS traffic-light buttons (x<48, y<24).
TRAFFIC_LIGHT_RECT = (0, 0, 48, 24)


def main():
    argv = sys.argv[1:]
    skip_tl = False
    if "--skip-traffic-lights" in argv:
        skip_tl = True
        argv = [a for a in argv if a != "--skip-traffic-lights"]
    if not argv:
        print(__doc__)
        return 1
    for path in argv:
        w, h, bpp, rows = png_inspect.read_png(path)
        hits = []
        for y in range(h):
            o = 0
            row = rows[y]
            for x in range(w):
                if skip_tl and x < TRAFFIC_LIGHT_RECT[2] and y < TRAFFIC_LIGHT_RECT[3]:
                    o += bpp
                    continue
                r, g, b = row[o], row[o + 1], row[o + 2]
                if r > 140 and g < 110 and b < 110 and r - max(g, b) > 60:
                    hits.append((x, y))
                o += bpp
        if hits:
            xs = [p[0] for p in hits]
            ys = [p[1] for p in hits]
            print(
                f"{path}: {len(hits)} red pixels, inside x={min(xs)}..{max(xs)} "
                f"y={min(ys)}..{max(ys)}"
            )
        else:
            print(f"{path}: no red text at all")
    return 0


if __name__ == "__main__":
    sys.exit(main())
