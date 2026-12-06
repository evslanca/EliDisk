"""Generate the Eli app icon PNG using only Python's standard library."""

from __future__ import annotations

import math
import struct
import zlib
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "src" / "ui" / "icon.png"
SIZE = 512
SCALE = 2


def rounded_rect_distance(x: float, y: float, left: float, top: float, right: float, bottom: float, radius: float) -> float:
    cx = (left + right) / 2
    cy = (top + bottom) / 2
    half_w = (right - left) / 2 - radius
    half_h = (bottom - top) / 2 - radius
    qx = abs(x - cx) - half_w
    qy = abs(y - cy) - half_h
    return math.hypot(max(qx, 0), max(qy, 0)) + min(max(qx, qy), 0) - radius


def segment_distance(x: float, y: float, ax: float, ay: float, bx: float, by: float) -> float:
    vx, vy = bx - ax, by - ay
    length_sq = vx * vx + vy * vy
    t = 0 if length_sq == 0 else max(0, min(1, ((x - ax) * vx + (y - ay) * vy) / length_sq))
    return math.hypot(x - (ax + t * vx), y - (ay + t * vy))


def circle_contains(x: float, y: float, cx: float, cy: float, radius: float) -> bool:
    return (x - cx) ** 2 + (y - cy) ** 2 <= radius * radius


def color_at(x: float, y: float) -> tuple[int, int, int, int]:
    outer = rounded_rect_distance(x, y, 14, 14, 498, 498, 104)
    if outer > 0:
        return 0, 0, 0, 0

    color = (9, 17, 30, 255)
    if outer > -8:
        color = (36, 57, 87, 255)

    panel = rounded_rect_distance(x, y, 76, 94, 436, 418, 54)
    if panel <= 0:
        color = (13, 25, 41, 255)
    if -17 <= panel <= 0:
        color = (24, 214, 160, 255)

    cyan = (64, 201, 214, 255)
    if (
        segment_distance(x, y, 123, 190, 185, 256) <= 11
        or segment_distance(x, y, 185, 256, 123, 322) <= 11
        or segment_distance(x, y, 237, 321, 323, 321) <= 11
    ):
        color = cyan
    if circle_contains(x, y, 361, 359, 12):
        color = (24, 214, 160, 255)
    if circle_contains(x, y, 401, 359, 12):
        color = cyan
    return color


def png_chunk(kind: bytes, data: bytes) -> bytes:
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)


def main() -> None:
    high_size = SIZE * SCALE
    high = bytearray(high_size * high_size * 4)
    for py in range(high_size):
        y = (py + 0.5) / SCALE
        row = py * high_size * 4
        for px in range(high_size):
            x = (px + 0.5) / SCALE
            i = row + px * 4
            high[i : i + 4] = bytes(color_at(x, y))

    raw = bytearray()
    for y in range(SIZE):
        raw.append(0)
        for x in range(SIZE):
            sums = [0, 0, 0, 0]
            for sy in range(SCALE):
                for sx in range(SCALE):
                    i = (((y * SCALE + sy) * high_size) + x * SCALE + sx) * 4
                    for channel in range(4):
                        sums[channel] += high[i + channel]
            raw.extend(value // (SCALE * SCALE) for value in sums)

    header = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    OUTPUT.write_bytes(b"\x89PNG\r\n\x1a\n" + png_chunk(b"IHDR", header) + png_chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + png_chunk(b"IEND", b""))
    print(f"Wrote {OUTPUT}")


if __name__ == "__main__":
    main()
