#!/usr/bin/env python3
"""Draws the icon of one test program: a rounded square with a simple white shape and transparent corners.

Usage: make-icon.py <fixture name> <output.ico>

Each program has its own colour and shape, so that a wrong icon is seen at once. The file has 16, 24, 32, 48, 64 and
128 pixels as 32-bit bitmaps and 256 pixels as PNG, as in real programs. The output depends only on the name.
"""
import struct
import sys
import zlib

SIZES = (16, 24, 32, 48, 64, 128, 256)
SAMPLES = 4  # per pixel side

# name: colour, shape. Shapes work in a square from 0 to 1.
DISC = lambda x, y: (x - 0.5) ** 2 + (y - 0.5) ** 2 < 0.0625
ARROW = lambda x, y: (abs(x - 0.5) < 0.08 and 0.2 < y < 0.55) or (0.48 < y < 0.74 and abs(x - 0.5) < 0.74 - y)
TRIANGLE = lambda x, y: 0.22 < y < 0.72 and abs(x - 0.5) < (y - 0.22) * 0.58
CROSS = lambda x, y: abs(x - 0.5) + abs(y - 0.5) < 0.42 and min(abs(x - y), abs(x + y - 1)) < 0.1
LOOKS = {
    "fx-hello": ((38, 110, 230), DISC),
    "fx-setup": ((32, 150, 90), ARROW),
    "fx-d3d9": ((120, 70, 200), TRIANGLE),
    "fx-d3d11": ((200, 60, 160), TRIANGLE),
    "fx-crash": ((210, 50, 45), CROSS),
    "fx-nowindow": ((110, 118, 130), CROSS),
    "fx-missing-dll": ((225, 130, 30), CROSS),
    "fx-hostile": ((30, 30, 34), CROSS),
    "fx-d3d12": ((235, 100, 60), TRIANGLE),
    "fx-crash-on": ((130, 30, 30), TRIANGLE),
    "fx-no-frames": ((70, 70, 90), TRIANGLE),
    "fx-slow-start": ((40, 170, 200), DISC),
    "fx-slow-d3d12": ((230, 170, 60), DISC),
    "fx-delay-dll": ((190, 160, 30), CROSS),
    "fx-debug-crt": ((90, 120, 60), CROSS),
    "fx-needs-mfc": ((20, 140, 160), DISC),
    "fx-last-word": ((150, 100, 220), DISC),
    "fx-redist": ((60, 90, 140), ARROW),
}


def in_square(x, y):
    margin, radius = 0.04, 0.2
    dx = max(margin + radius - x, x - (1 - margin - radius), 0)
    dy = max(margin + radius - y, y - (1 - margin - radius), 0)
    return dx * dx + dy * dy < radius * radius


def draw(size, colour, shape):
    """Rows from the top, each a list of (red, green, blue, alpha)."""
    rows = []
    for row in range(size):
        line = []
        for column in range(size):
            square = white = 0
            for i in range(SAMPLES * SAMPLES):
                x = (column + (i % SAMPLES + 0.5) / SAMPLES) / size
                y = (row + (i // SAMPLES + 0.5) / SAMPLES) / size
                if in_square(x, y):
                    square += 1
                    white += shape(x, y)
            alpha = square * 255 // (SAMPLES * SAMPLES)
            mix = white / square if square else 0
            line.append(tuple(round(c + (255 - c) * mix) for c in colour) + (alpha,))
        rows.append(line)
    return rows


def bitmap(size, rows):
    pixels = b"".join(bytes((b, g, r, a)) for line in reversed(rows) for r, g, b, a in line)
    mask = b""
    for line in reversed(rows):
        bits = "".join("1" if pixel[3] == 0 else "0" for pixel in line)
        bits += "0" * (-len(bits) % 32)
        mask += int(bits, 2).to_bytes(len(bits) // 8, "big")
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, len(pixels) + len(mask), 0, 0, 0, 0)
    return header + pixels + mask


def png(size, rows):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    raw = b"".join(b"\0" + b"".join(bytes(pixel) for pixel in line) for line in rows)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def main():
    if len(sys.argv) != 3 or sys.argv[1] not in LOOKS:
        sys.exit(__doc__)
    colour, shape = LOOKS[sys.argv[1]]
    images = []
    for size in SIZES:
        rows = draw(size, colour, shape)
        images.append(png(size, rows) if size == 256 else bitmap(size, rows))
    offset = 6 + 16 * len(images)
    entries = b""
    for size, image in zip(SIZES, images):
        entries += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(image), offset)
        offset += len(image)
    with open(sys.argv[2], "wb") as file:
        file.write(struct.pack("<HHH", 0, 1, len(images)) + entries + b"".join(images))


main()
