"""Wrote ../depths.ico: one image for each way to store pixels, each of a different size, so a test asks for it by size.
../icons.exe carries it by name, beside a plain blue icon with the number 7:

    python3 icons.py ..
    x86_64-w64-mingw32-windres icons.rc icons.o
    x86_64-w64-mingw32-clang -nostdlib -s -Wl,-e,start -o ../icons.exe icons.c icons.o

The same with i686-w64-mingw32 and the entry _start made ../icons32.exe.
"""

import struct
import sys
import zlib

RED, GREEN, BLUE, WHITE, BLACK = (255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 255), (0, 0, 0)


def seen(x, y, side):
    return x + y >= side // 4


def quarters(x, y, side):
    return [[RED, GREEN], [BLUE, WHITE]][y >= side // 2][x >= side // 2]


def halves(x, y, side):
    return WHITE if x >= side // 2 else BLACK


def rows(side, bits, pixel):
    """Rows from the bottom up, each filled to four bytes."""
    out = b""
    for y in reversed(range(side)):
        line = 0
        for x in range(side):
            line = line << bits | pixel(x, y)
        length = (side * bits + 31) // 32 * 4
        out += (line << (length * 8 - side * bits)).to_bytes(length, "big")
    return out


def swapped(value, size):
    return int.from_bytes(value.to_bytes(size, "little"), "big")


def bitmap(side, bits, picture, palette=(), alpha=None):
    def pixel(x, y):
        r, g, b = picture(x, y, side)
        if bits <= 8:
            return palette.index((r, g, b))
        if bits == 16:
            return swapped(r >> 3 << 10 | g >> 3 << 5 | b >> 3, 2)
        value = r << 16 | g << 8 | b
        return swapped(value, 3) if bits == 24 else swapped(value | alpha(x, y) << 24, 4)

    header = struct.pack("<IiiHHIIiiII", 40, side, 2 * side, 1, bits, 0, 0, 0, 0, len(palette), 0)
    colours = b"".join(bytes((b, g, r, 0)) for r, g, b in palette)
    return header + colours + rows(side, bits, pixel) + rows(side, 1, lambda x, y: not seen(x, y, side))


def png(side, picture):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    lines = b"".join(
        b"\0" + b"".join(bytes((*picture(x, y, side), 255 if seen(x, y, side) else 0)) for x in range(side))
        for y in range(side)
    )
    header = struct.pack(">IIBBBBB", side, side, 8, 6, 0, 0, 0)
    parts = chunk(b"IHDR", header), chunk(b"IDAT", zlib.compress(lines, 9)), chunk(b"IEND", b"")
    return b"\x89PNG\r\n\x1a\n" + b"".join(parts)


def icon(images):
    at = 6 + 16 * len(images)
    out = struct.pack("<HHH", 0, 1, len(images))
    for side, bits, data in images:
        out += struct.pack("<BBBBHHII", side % 256, side % 256, 0, 0, 1, bits, len(data), at)
        at += len(data)
    return out + b"".join(data for _, _, data in images)


small = [WHITE, BLACK, RED, GREEN, BLUE]
large = [(i, 0, 128) for i in range(250)] + small
depths = [
    (16, 1, bitmap(16, 1, halves, [BLACK, WHITE])),
    (20, 4, bitmap(20, 4, quarters, small)),
    (24, 8, bitmap(24, 8, quarters, large)),
    (28, 16, bitmap(28, 16, quarters)),
    (32, 4, bitmap(32, 4, halves, small)),  # the same size with fewer colours, listed first
    (32, 24, bitmap(32, 24, quarters)),
    (40, 32, bitmap(40, 32, quarters, alpha=lambda x, y: 128 if seen(x, y, 40) else 0)),
    (44, 32, bitmap(44, 32, quarters, alpha=lambda x, y: 0)),  # from before alpha: only the mask counts
    (64, 32, png(64, quarters)),
]
blue = [(32, 24, bitmap(32, 24, lambda x, y, side: BLUE))]
for name, images in (("depths", depths), ("blue", blue)):
    with open(f"{sys.argv[1]}/{name}.ico", "wb") as file:
        file.write(icon(images))
