#!/usr/bin/env python3
"""Erzeugt die Bilder für den Fallkatalog. Nur gerechnete Landschaften."""
import math
import pathlib
import struct
import zlib

HERE = pathlib.Path(__file__).parent


def png(name, w, h, pixel):
    rows = b"".join(
        b"\0" + b"".join(bytes(max(0, min(255, int(c))) for c in pixel(x / w, y / h)) for x in range(w))
        for y in range(h)
    )
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    head = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")
    (HERE / name).write_bytes(data)


def berge(x, y):
    """Drei Bergketten vor hellem Himmel mit Sonne, davor ein See."""
    if math.hypot((x - 0.74) * 1.6, y - 0.2) < 0.075:
        return (255, 244, 200)
    for base, amp, freq, shade in ((0.72, 0.05, 9, 45), (0.6, 0.1, 5, 95), (0.48, 0.14, 3, 150)):
        ridge = base - amp * (math.sin(x * freq + base * 9) + 0.4 * math.sin(x * freq * 3.1))
        if ridge < y < 0.8:
            light = shade + 40 * (y - ridge)
            return (light * 0.8, light, light * 0.9)
    if y >= 0.8:
        wave = 12 * math.sin(y * 260 + 3 * math.sin(x * 14))
        return (120 + wave, 150 + wave, 175 + wave)
    return (170 + 90 * y, 195 + 70 * y, 235)


if __name__ == "__main__":
    png("berge.png", 1000, 640, berge)
