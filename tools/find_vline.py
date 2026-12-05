# Find vertical lines of one exact colour inside a horizontal band.
#
# Usage: python tools/find_vline.py FILE RRGGBB y0 y1
# Prints, for every x, how many pixels in rows y0..y1 are exactly RRGGBB,
# keeping only x columns that are mostly filled (so a rule shows up and text
# does not). Used to measure the details list's column dividers.

import sys
import zlib
import struct

sys.stdout.reconfigure(encoding="utf-8")


def read_png(path):
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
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
    path = sys.argv[1]
    want = sys.argv[2].lstrip("#")
    y0 = int(sys.argv[3])
    y1 = int(sys.argv[4])
    r, g, b = int(want[0:2], 16), int(want[2:4], 16), int(want[4:6], 16)
    width, height, bpp, rows = read_png(path)
    y1 = min(y1, height - 1)
    band = y1 - y0 + 1
    counts = [0] * width
    for y in range(y0, y1 + 1):
        row = rows[y]
        for x in range(width):
            i = x * bpp
            if row[i] == r and row[i + 1] == g and row[i + 2] == b:
                counts[x] += 1
    need = max(1, int(band * 0.7))
    hits = [(x, c) for x, c in enumerate(counts) if c >= need]
    print(f"{path}: #{want.upper()} rows {y0}..{y1} ({band} rows), mostly-filled columns (>= {need} px)")
    if not hits:
        print("  none")
        return
    # Group neighbouring x into runs, which is what a thick rule looks like.
    runs = []
    start = last = hits[0][0]
    best = hits[0][1]
    for x, c in hits[1:]:
        if x == last + 1:
            last = x
            best = max(best, c)
        else:
            runs.append((start, last, best))
            start = last = x
            best = c
    runs.append((start, last, best))
    for a, z, c in runs:
        print(f"  x={a}..{z}  tallest={c}/{band}")
    print(f"  {len(runs)} run(s)")


main()
