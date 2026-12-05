"""Read a PNG's pixels with nothing but Python's own zlib, and report where the ink is.

  python tools/png_inspect.py shots/chinese.png            # overall summary + row profile
  python tools/png_inspect.py shots/chinese.png 30 90      # ink inside rows 30..90

A pixel counts as "ink" when it is clearly darker than white, so text and button
outlines count and the page background does not.
"""
import struct
import sys
import zlib
import pathlib


def read_png(path):
    data = pathlib.Path(path).read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", "not a PNG"
    pos = 8
    idat = b""
    w = h = depth = ctype = None
    while pos < len(data):
        (length,) = struct.unpack(">I", data[pos : pos + 4])
        kind = data[pos + 4 : pos + 8]
        body = data[pos + 8 : pos + 8 + length]
        if kind == b"IHDR":
            w, h, depth, ctype, _comp, _filt, inter = struct.unpack(">IIBBBBB", body)
            assert depth == 8 and inter == 0, f"unsupported depth {depth} interlace {inter}"
            assert ctype in (2, 6), f"unsupported colour type {ctype}"
        elif kind == b"IDAT":
            idat += body
        elif kind == b"IEND":
            break
        pos += 12 + length
    raw = zlib.decompress(idat)
    bpp = 4 if ctype == 6 else 3
    stride = w * bpp
    rows = []
    prev = bytearray(stride)
    p = 0
    for _ in range(h):
        f = raw[p]
        p += 1
        line = bytearray(raw[p : p + stride])
        p += stride
        if f == 1:
            for i in range(bpp, stride):
                line[i] = (line[i] + line[i - bpp]) & 0xFF
        elif f == 2:
            for i in range(stride):
                line[i] = (line[i] + prev[i]) & 0xFF
        elif f == 3:
            for i in range(stride):
                left = line[i - bpp] if i >= bpp else 0
                line[i] = (line[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif f == 4:
            for i in range(stride):
                a = line[i - bpp] if i >= bpp else 0
                b = prev[i]
                c = prev[i - bpp] if i >= bpp else 0
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                pred = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                line[i] = (line[i] + pred) & 0xFF
        rows.append(bytes(line))
        prev = line
    return w, h, bpp, rows


def ink(x, y, bpp, rows, threshold=150):
    o = x * bpp
    r, g, b = rows[y][o], rows[y][o + 1], rows[y][o + 2]
    if bpp == 4 and rows[y][o + 3] < 128:
        return False
    return (r + g + b) / 3 < threshold


def main():
    argv = sys.argv[1:]
    if not argv:
        print(__doc__)
        return 1
    path = argv[0]
    w, h, bpp, rows = read_png(path)
    print(f"{path}: {w}x{h}, {bpp} bytes per pixel")
    y0, y1 = 0, h
    if len(argv) >= 3:
        y0, y1 = int(argv[1]), int(argv[2])
    counts = [(y, sum(1 for x in range(w) if ink(x, y, bpp, rows))) for y in range(y0, min(y1, h))]
    busiest = sorted(counts, key=lambda t: -t[1])[:12]
    print("rows with most ink:", ", ".join(f"y={y}:{c}px" for y, c in busiest))
    xs = [x for y in range(y0, min(y1, h)) for x in range(w) if ink(x, y, bpp, rows)]
    if xs:
        print(f"ink spans x={min(xs)}..{max(xs)} inside rows {y0}..{min(y1, h) - 1}")
    else:
        print(f"no ink at all inside rows {y0}..{min(y1, h) - 1}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
