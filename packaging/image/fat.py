"""Kleine Änderungen an der FAT32-Boot-Partition ohne Mount.

Kann nur, was der Bau braucht: Dateien im Hauptordner lesen, löschen und mit
kurzem Namen (8.3) schreiben. Frei gewordene Bereiche werden genullt.
"""
import datetime
import struct

END = 0x0FFFFFF8


class Fat32:
    def __init__(self, data, epoch):
        self.b = data
        sector, self.per, reserved, fats = struct.unpack_from("<HBHB", data, 11)
        self.size_fat, = struct.unpack_from("<I", data, 36)
        self.root, info = struct.unpack_from("<IH", data, 44)
        total, = struct.unpack_from("<I", data, 32)
        if data[82:87] != b"FAT32" or sector != 512:
            raise SystemExit("Boot-Partition ist kein FAT32 mit 512-Byte-Sektoren")
        self.cluster = self.per * 512
        self.fats = [(reserved + i * self.size_fat) * 512 for i in range(fats)]
        self.data = (reserved + fats * self.size_fat) * 512
        self.count = (total * 512 - self.data) // self.cluster
        self.info = info * 512
        t = datetime.datetime.fromtimestamp(epoch, datetime.timezone.utc)
        self.stamp = (t.hour << 11 | t.minute << 5 | t.second // 2, (t.year - 1980) << 9 | t.month << 5 | t.day)

    def next(self, n):
        return struct.unpack_from("<I", self.b, self.fats[0] + 4 * n)[0] & 0x0FFFFFFF

    def set(self, n, value):
        for f in self.fats:
            old, = struct.unpack_from("<I", self.b, f + 4 * n)
            struct.pack_into("<I", self.b, f + 4 * n, old & 0xF0000000 | value)

    def chain(self, n):
        out = []
        while 2 <= n < END:
            out.append(n)
            if len(out) > self.count:
                raise SystemExit("FAT-Kette läuft im Kreis")
            n = self.next(n)
        return out

    def at(self, n):
        return self.data + (n - 2) * self.cluster

    def slots(self):
        for n in self.chain(self.root):
            yield from range(self.at(n), self.at(n) + self.cluster, 32)

    def entries(self):
        """{Name: (Position, Positionen des langen Namens, Startcluster, Größe, Ordner?)}"""
        out, long, places = {}, "", []
        for p in self.slots():
            first = self.b[p]
            if first == 0:
                break
            attr = self.b[p + 11]
            if first == 0xE5:
                long, places = "", []
            elif attr == 0x0F:
                raw = bytes(self.b[p + 1 : p + 11] + self.b[p + 14 : p + 26] + self.b[p + 28 : p + 32])
                long = raw.decode("utf-16-le").split("\0")[0] + long
                places.append(p)
            else:
                if not attr & 0x08:
                    base, ext = (bytes(self.b[p + a : p + z]).decode("cp437").rstrip() for a, z in ((0, 8), (8, 11)))
                    flags = self.b[p + 12]
                    base = base.lower() if flags & 0x08 else base
                    ext = ext.lower() if flags & 0x10 else ext
                    hi, = struct.unpack_from("<H", self.b, p + 20)
                    lo, size = struct.unpack_from("<HI", self.b, p + 26)
                    out[long or (f"{base}.{ext}" if ext else base)] = (p, places, hi << 16 | lo, size, bool(attr & 0x10))
                long, places = "", []
        return out

    def read(self, name):
        _, _, start, size, _ = self.entries()[name]
        return b"".join(bytes(self.b[self.at(n) : self.at(n) + self.cluster]) for n in self.chain(start))[:size]

    def remove(self, name):
        p, places, start, _, folder = self.entries()[name]
        if folder:
            raise SystemExit(f"{name} ist ein Ordner")
        for n in self.chain(start):
            self.b[self.at(n) : self.at(n) + self.cluster] = bytes(self.cluster)
            self.set(n, 0)
        for q in (*places, p):
            self.b[q : q + 32] = b"\xe5" + bytes(31)

    def write(self, name, content):
        if name in self.entries():
            self.remove(name)
        base, _, ext = name.partition(".")
        if len(base) > 8 or len(ext) > 3 or not (base + ext).isalnum():
            raise SystemExit(f"{name}: nur kurze Namen")
        flags = (0x08 if base.islower() else 0) | (0x10 if ext.islower() else 0)
        need = max(1, -(-len(content) // self.cluster))
        free = [n for n in range(2, self.count + 2) if self.next(n) == 0][:need]
        slot = next((p for p in self.slots() if self.b[p] in (0, 0xE5)), None)
        if len(free) < need or slot is None:
            raise SystemExit("Boot-Partition ist voll")
        # Der erste Nulleintrag beendet den Ordner; der nächste muss es bleiben.
        for i, n in enumerate(free):
            self.set(n, free[i + 1] if i + 1 < need else 0x0FFFFFFF)
            piece = content[i * self.cluster : (i + 1) * self.cluster]
            self.b[self.at(n) : self.at(n) + self.cluster] = piece.ljust(self.cluster, b"\0")
        time, date = self.stamp
        self.b[slot : slot + 32] = struct.pack(
            "<8s3sBBBHHHHHHHI",
            base.upper().ljust(8).encode(), ext.upper().ljust(3).encode(),
            0x20, flags, 0, time, date, date, free[0] >> 16, time, date, free[0] & 0xFFFF, len(content),
        )

    def finish(self):
        """Zähler für freie Bereiche nachführen."""
        free = [n for n in range(2, self.count + 2) if self.next(n) == 0]
        for base in {self.info, self.info + 6 * 512}:
            if self.b[base : base + 4] == b"RRaA":
                struct.pack_into("<II", self.b, base + 488, len(free), free[0] if free else 0xFFFFFFFF)
