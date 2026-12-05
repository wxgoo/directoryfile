"""Draw the program icon.

The window icon and the icon Explorer shows for the folder handler come
from here. A modern flat "app tile" is drawn from scratch - a rounded blue
tile with a white folder and a divider that hints at the two file panes.

Pure standard library: the PNGs are written by hand (zlib is enough) and
packed into an .ico container. Run it from anywhere:

    python tools/make_icon.py
"""
import math
import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ASSETS = ROOT / "assets"

# The design is drawn in a 256x256 grid and scaled to every icon size.
TILE = (8.0, 8.0, 248.0, 248.0, 56.0)          # x0, y0, x1, y1, radius
TAB = (60.0, 72.0, 130.0, 112.0, 12.0)
BODY = (58.0, 96.0, 198.0, 176.0, 14.0)
DIVIDER = (146.0, 154.0, 108.0, 162.0)   # x0, x1, y0, y1
TOP_COLOR = (0x5C, 0x9C, 0xFF)
BOTTOM_COLOR = (0x1B, 0x4B, 0xD4)
FOLDER_COLOR = (0xFF, 0xFF, 0xFF)
DIVIDER_COLOR = (0x2E, 0x69, 0xDF)


def rounded_rect_distance(x, y, rect):
    x0, y0, x1, y1, r = rect
    dx = max(x0 + r - x, 0.0, x - (x1 - r))
    dy = max(y0 + r - y, 0.0, y - (y1 - r))
    return math.hypot(dx, dy) - r


def blend(dst, src, alpha):
    return tuple(int(round(d + (s - d) * alpha)) for d, s in zip(dst, src))


def render(size, scale=4):
    """Render the icon at `size` pixels, supersampled `scale` times."""
    n = size * scale
    k = n / 256.0
    pixels = bytearray(n * n * 4)

    def to_px(v):
        return v * k

    tile = tuple(to_px(v) for v in TILE[:4]) + (to_px(TILE[4]),)
    tab = tuple(to_px(v) for v in TAB[:4]) + (to_px(TAB[4]),)
    body = tuple(to_px(v) for v in BODY[:4]) + (to_px(BODY[4]),)
    divider = tuple(to_px(v) for v in DIVIDER)

    for py in range(n):
        y = py + 0.5
        row = py * n * 4
        for px in range(n):
            x = px + 0.5
            if rounded_rect_distance(x, y, tile) > 0:
                continue
            # Blue tile with a vertical gradient.
            t = min(max(y / n, 0.0), 1.0)
            color = tuple(
                int(round(a + (b - a) * t)) for a, b in zip(TOP_COLOR, BOTTOM_COLOR)
            )
            if rounded_rect_distance(x, y, tab) <= 0 or rounded_rect_distance(x, y, body) <= 0:
                color = FOLDER_COLOR
            if divider[0] <= x <= divider[1] and divider[2] <= y <= divider[3]:
                color = DIVIDER_COLOR
            i = row + px * 4
            pixels[i] = color[0]
            pixels[i + 1] = color[1]
            pixels[i + 2] = color[2]
            pixels[i + 3] = 255

    # Box filter back down to the wanted size.
    out = bytearray(size * size * 4)
    for y in range(size):
        for x in range(size):
            r = g = b = a = 0
            for sy in range(scale):
                for sx in range(scale):
                    i = ((y * scale + sy) * n + (x * scale + sx)) * 4
                    r += pixels[i]
                    g += pixels[i + 1]
                    b += pixels[i + 2]
                    a += pixels[i + 3]
            count = scale * scale
            i = (y * size + x) * 4
            out[i] = r // count
            out[i + 1] = g // count
            out[i + 2] = b // count
            out[i + 3] = a // count
    return bytes(out)


def png_bytes(width, height, rgba):
    raw = b"".join(
        b"\x00" + rgba[y * width * 4 : (y + 1) * width * 4] for y in range(height)
    )

    def chunk(tag, data):
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def write_ico(path, entries):
    """entries: list of (size, png data)."""
    out = bytearray(struct.pack("<HHH", 0, 1, len(entries)))
    offset = 6 + 16 * len(entries)
    for size, data in entries:
        dim = 0 if size >= 256 else size
        out += struct.pack(
            "<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset
        )
        offset += len(data)
    for _, data in entries:
        out += data
    Path(path).write_bytes(bytes(out))


def main():
    ASSETS.mkdir(parents=True, exist_ok=True)
    master = render(256)
    (ASSETS / "directoryfile.png").write_bytes(png_bytes(256, 256, master))

    sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
    entries = []
    for size in sizes:
        if size == 256:
            data = png_bytes(256, 256, master)
        else:
            data = png_bytes(size, size, render(size))
        entries.append((size, data))
    write_ico(ASSETS / "directoryfile.ico", entries)
    for name in ("directoryfile.png", "directoryfile.ico"):
        path = ASSETS / name
        print("%-28s %8d bytes" % (path, path.stat().st_size))


if __name__ == "__main__":
    main()
