"""Draws the app icon: a live-chart line on a dark card, in the default look's colours (ui/theme.slint).

python3 tools/make_icon.py   writes ui/icon.png (256 px, the window icon) and ui/icon.ico (every size Windows
asks for, embedded in the .exe by build.rs). Standard library only: shapes are sampled 4 × 4 times per pixel.
"""

import struct
import zlib
from pathlib import Path

SIZES = [16, 20, 24, 32, 40, 48, 64, 256]
SAMPLES = 4
# A 256-unit design grid.
CARD = (8, 8, 248, 248, 52)  # left, top, right, bottom, corner radius
CARD_COLOR = (0x16, 0x1B, 0x22)
BORDER_COLOR = (0x2A, 0x33, 0x40)
LINE_COLOR = (0x4F, 0x8C, 0xFF)
LINE = [(44, 168), (84, 168), (108, 112), (140, 192), (170, 72), (196, 148), (212, 148)]
FLOOR = 212  # where the area under the line ends


def inside_card(x, y, inset=0.0):
    left, top, right, bottom, radius = CARD
    left, top, right, bottom, radius = left + inset, top + inset, right - inset, bottom - inset, radius - inset
    cx = min(max(x, left + radius), right - radius)
    cy = min(max(y, top + radius), bottom - radius)
    return (x - cx) ** 2 + (y - cy) ** 2 <= radius**2 and left <= x <= right and top <= y <= bottom


def line_distance(x, y):
    best = float("inf")
    for (ax, ay), (bx, by) in zip(LINE, LINE[1:]):
        dx, dy = bx - ax, by - ay
        t = max(0.0, min(1.0, ((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)))
        best = min(best, (x - ax - t * dx) ** 2 + (y - ay - t * dy) ** 2)
    return best**0.5


def line_y(x):
    for (ax, ay), (bx, by) in zip(LINE, LINE[1:]):
        if ax <= x <= bx:
            return ay + (by - ay) * (x - ax) / (bx - ax)
    return None


def sample(x, y, size):
    """The colour and opacity at one point of the design grid."""
    if not inside_card(x, y):
        return None
    # The line and border stay at least ~1.6 px and ~1 px wide at the smallest sizes.
    unit = 256 / size
    half_width = max(9.0, 0.8 * unit)
    if line_distance(x, y) <= half_width:
        return LINE_COLOR
    top = line_y(x)
    if top is not None and top < y <= FLOOR:
        return blend(LINE_COLOR, CARD_COLOR, 0.28)
    if not inside_card(x, y, max(3.0, unit)):
        return BORDER_COLOR
    return CARD_COLOR


def blend(front, back, alpha):
    return tuple(round(f * alpha + b * (1 - alpha)) for f, b in zip(front, back))


def render(size):
    """RGBA rows, premultiplied while averaging, then stored straight."""
    rows = []
    scale = 256 / size
    for py in range(size):
        row = bytearray()
        for px in range(size):
            r = g = b = a = 0
            for sy in range(SAMPLES):
                for sx in range(SAMPLES):
                    color = sample((px + (sx + 0.5) / SAMPLES) * scale, (py + (sy + 0.5) / SAMPLES) * scale, size)
                    if color:
                        r, g, b, a = r + color[0], g + color[1], b + color[2], a + 1
            if a:
                row += bytes((round(r / a), round(g / a), round(b / a), round(255 * a / SAMPLES**2)))
            else:
                row += bytes(4)
        rows.append(bytes(row))
    return rows


def png(size, rows):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    raw = b"".join(b"\0" + row for row in rows)
    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def ico(images):
    """PNG-compressed entries, which Windows reads since Vista."""
    offset = 6 + 16 * len(images)
    directory, data = b"", b""
    for size, image in images:
        side = 0 if size == 256 else size  # 0 means 256
        directory += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(image), offset + len(data))
        data += image
    return struct.pack("<HHH", 0, 1, len(images)) + directory + data


def main():
    ui = Path(__file__).resolve().parent.parent / "ui"
    images = [(size, png(size, render(size))) for size in SIZES]
    (ui / "icon.png").write_bytes(images[-1][1])
    (ui / "icon.ico").write_bytes(ico(images))


if __name__ == "__main__":
    main()
