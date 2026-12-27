"""Prüft ein fertiges Programm: python3 check_elf.py ZIEL DATEI [SCHLÜSSELHEX …]

Richtige Architektur (armv6 heißt: ELF-Attribut v6, kein v7-Code), statisch
gebunden, Größe im Rahmen, und jeder angegebene öffentliche Schlüssel ist
enthalten. Ein Programm ohne Schlüssel würde nie wieder ein Update annehmen.
"""
import pathlib
import struct
import sys

# Der PC-Bau ist größer als die für den Pi und läuft nie auf einem Rahmen.
LIMIT = {"armv6": 24 << 20, "aarch64": 24 << 20, "x86_64": 28 << 20}
MACHINE = {"armv6": 40, "aarch64": 183, "x86_64": 62}
# Tag_CPU_arch: 6 = v6, 7 = v6KZ, 8 = v6T2 (kennt der Zero W nicht), 9 = v6K, 10 = v7
V6 = {6: "v6", 7: "v6KZ", 9: "v6K"}


def uleb(b, at):
    value = shift = 0
    while True:
        byte = b[at]
        at += 1
        value |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            return value, at


def cpu_arch(attr):
    """Tag_CPU_arch aus .ARM.attributes."""
    if attr[:1] != b"A":
        return None
    at = 1
    while at < len(attr):
        size = struct.unpack_from("<I", attr, at)[0]
        end = at + size
        name_end = attr.index(b"\0", at + 4)
        if attr[at + 4 : name_end] == b"aeabi":
            p = name_end + 1
            while p < end:
                sub = p
                tag, p = uleb(attr, p)
                length = struct.unpack_from("<I", attr, p)[0]
                p += 4
                while tag == 1 and p < sub + length:
                    t, p = uleb(attr, p)
                    # 4, 5 und 67 sind Texte, 32 ist Zahl und Text.
                    if t == 32:
                        _, p = uleb(attr, p)
                    if t in (4, 5, 32) or (t > 32 and t % 2):
                        p = attr.index(b"\0", p) + 1
                        continue
                    value, p = uleb(attr, p)
                    if t == 6:
                        return value
                p = sub + length
        at = end
    return None


def check(target, path, keys):
    b = path.read_bytes()
    if b[:4] != b"\x7fELF":
        return "kein ELF-Programm"
    if len(b) > LIMIT[target]:
        return f"zu groß: {len(b)} Bytes"
    wide = b[4] == 2
    if struct.unpack_from("<H", b, 18)[0] != MACHINE[target]:
        return "falsche Architektur"
    if wide:
        phoff, shoff = struct.unpack_from("<QQ", b, 32)
        phsize, phnum, shsize, shnum, _ = struct.unpack_from("<5H", b, 54)
    else:
        phoff, shoff = struct.unpack_from("<II", b, 28)
        phsize, phnum, shsize, shnum, _ = struct.unpack_from("<5H", b, 42)
    if any(struct.unpack_from("<I", b, phoff + i * phsize)[0] == 3 for i in range(phnum)):
        return "nicht statisch gebunden"
    if target == "armv6":
        arch = None
        for i in range(shnum):
            at = shoff + i * shsize
            if struct.unpack_from("<I", b, at + 4)[0] == 0x70000003:
                off, size = struct.unpack_from("<II", b, at + 16)
                arch = cpu_arch(b[off : off + size])
        if arch not in V6:
            return f"Tag_CPU_arch ist {arch}, nicht v6"
    if b"EINK_TEST_UPDATE" in b:
        return "Testbau: fragt einen anderen Updateserver"
    for key in keys:
        if bytes.fromhex(key) not in b:
            return f"öffentlicher Schlüssel {key[:8]}… fehlt im Programm"
    return None


if __name__ == "__main__":
    problem = check(sys.argv[1], pathlib.Path(sys.argv[2]), sys.argv[3:])
    if problem:
        sys.exit(f"{sys.argv[2]}: {problem}")
    print(f"{sys.argv[2]}: {sys.argv[1]} in Ordnung")
