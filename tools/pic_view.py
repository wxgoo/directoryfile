# Look at a screenshot strip: ASCII art plus long colour runs.
#
# Usage: python tools/pic_view.py FILE [step_x] [step_y] [x0] [x1] [y0] [y1]
# Each character is step_x by step_y pixels, dark = character, light = space.
# After the art it lists runs of one exact colour longer than 8 pixels in a
# mostly-uniform row, which is how fields, plates and rules are found.

import sys
import zlib
import struct

sys.stdout.reconfigure(encoding="utf-8")

RAMP = "@%#*+=-:. "


def read_png(path):
    data = open(path, "rb").read()
    pos = 8
    idat = b""
    width = height = depth = colour = 0
    while pos < len(data):
        (ln,) = struct.unpack(">I", data[pos : pos + 4])
        kind = data[pos + 4 : pos + 8]
        body = data[pos + 8 : pos + 8 + ln]
        if kind == b"IHDR":
            width, height, depth, colour = struct.unpack(">IIBB", body[:10])
        elif kind == b"IDAT":
            idat += body
        elif kind == b"IEND":
            break
        pos += 12 + ln
    assert depth == 8 and colour in (0, 2, 4, 6), "unsupported PNG"
    bpp = {0: 1, 2: 3, 4: 2, 6: 4}[colour]
    raw = zlib.decompress(idat)
    stride = width * bpp
    rows = []
    prev = bytearray(stride)
    at = 0
    for _ in range(height):
        ftype = raw[at]
        at += 1
        line = bytearray(raw[at : at + stride])
        at += stride
        if ftype == 1:
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 0xFF
        elif ftype == 2:
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 0xFF
        elif ftype == 3:
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif ftype == 4:
            for i in range(stride):
                a = line[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pred = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                line[i] = (line[i] + pred) & 0xFF
        rows.append(bytes(line))
        prev = line
    return width, height, bpp, rows


def main():
    path = sys.argv[1]
    sx = int(sys.argv[2]) if len(sys.argv) > 2 else 2
    sy = int(sys.argv[3]) if len(sys.argv) > 3 else 3
    width, height, bpp, rows = read_png(path)
    x0 = int(sys.argv[4]) if len(sys.argv) > 4 else 0
    x1 = int(sys.argv[5]) if len(sys.argv) > 5 else width - 1
    y0 = int(sys.argv[6]) if len(sys.argv) > 6 else 0
    y1 = int(sys.argv[7]) if len(sys.argv) > 7 else height - 1
    x1 = min(x1, width - 1)
    y1 = min(y1, height - 1)
    print(f"{path}: {width}x{height}, {bpp} bytes/px, box x={x0}..{x1} y={y0}..{y1}")
    print(f"art: 1 char = {sx}x{sy} px, dark = ink")
    for y in range(y0, y1 + 1, sy):
        line = []
        for x in range(x0, x1 + 1, sx):
            total = 0
            n = 0
            for yy in range(y, min(y + sy, y1 + 1)):
                row = rows[yy]
                for xx in range(x, min(x + sx, x1 + 1)):
                    i = xx * bpp
                    lum = (row[i] * 299 + row[i + 1] * 587 + row[i + 2] * 114) // 1000
                    total += lum
                    n += 1
            lum = total // max(1, n)
            # 0 = black, 255 = white; map so white is a space
            idx = min(len(RAMP) - 1, (255 - lum) * (len(RAMP) - 1) // 255)
            line.append(RAMP[idx])
        print(f"{y:4d} |" + "".join(line) + "|")
    print()
    print("long single-colour runs (>= 12 px) per sampled row")
    for y in range(y0, y1 + 1, max(1, sy)):
        row = rows[y]
        runs = []
        start = 0
        cur = row[0:3]
        for x in range(1, x1 + 1):
            px = row[x * bpp : x * bpp + 3]
            if px != cur:
                if x - start >= 12:
                    runs.append((start, x - 1, cur.hex().upper()))
                start = x
                cur = px
        if x1 + 1 - start >= 12:
            runs.append((start, x1, cur.hex().upper()))
        if 0 < len(runs) <= 8:
            text = "  ".join(f"#{c} x{a}..{b}" for a, b, c in runs)
            print(f"{y:4d} | {text}")


main()
