# Locate one picture inside another (a rough template match).
#
# Usage: python tools/find_crop.py BIG.png SMALL.png [step]
# Tries every offset of SMALL inside BIG, compares a grid of sample pixels and
# prints the few best offsets with the share of samples that match exactly.
# Used to work out which part of a screenshot an attached strip was cut from.

import sys
import zlib
import struct

sys.stdout.reconfigure(encoding="utf-8")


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
    assert depth == 8 and colour in (2, 6), "need an 8-bit RGB or RGBA PNG"
    bpp = 3 if colour == 2 else 4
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
    big_path, small_path = sys.argv[1], sys.argv[2]
    step = int(sys.argv[3]) if len(sys.argv) > 3 else 4
    bw, bh, bbpp, big = read_png(big_path)
    sw, sh, sbpp, small = read_png(small_path)
    print(f"big {bw}x{bh}, small {sw}x{sh}, sampling every {step} px")
    # Sample points inside the small picture.
    pts = [(x, y) for y in range(0, sh, step) for x in range(0, sw, step)]
    want = [small[y][x * sbpp : x * sbpp + 3] for x, y in pts]
    best = []
    for oy in range(0, bh - sh + 1, 2):
        for ox in range(0, bw - sw + 1, 2):
            hit = 0
            for (x, y), keep in zip(pts, want):
                row = big[oy + y]
                if row[(ox + x) * bbpp : (ox + x) * bbpp + 3] == keep:
                    hit += 1
            share = hit / len(pts)
            if share > 0.6:
                best.append((share, ox, oy))
    best.sort(reverse=True)
    if not best:
        print("no offset matched more than 60 % - the strip was probably not cut from this picture")
        return
    for share, ox, oy in best[:5]:
        print(f"  offset x={ox} y={oy}: {share * 100:.1f} % of samples identical")


main()
