#!/usr/bin/env python3
"""Untersucht ein fertiges Image, ohne es zu starten.

  pruefen.py bilderrahmen-2.1.0.img[.xz] [--verboten liste.txt] [--programm eink-armv6]

Prüft Partitionen, Dateisysteme, Startdateien, Konten, Dienste, Rechte, Pakete
und Bibliotheken und sucht im ganzen Image, auch in freien Blöcken, nach
Geheimnissen und Spuren des Baurechners. `liste.txt` enthält je Zeile einen
Text, der nicht vorkommen darf (Namen, Adressen); sie gehört nicht ins Repo.
Ende 0 nur, wenn alles stimmt.
"""
import argparse
import getpass
import os
import pathlib
import platform
import re
import shutil
import struct
import subprocess
import sys
import tempfile

import bau
import ext4
from fat import Fat32

MIB = 1 << 20
SETUID = {
    "/usr/bin/chage", "/usr/bin/chfn", "/usr/bin/chsh", "/usr/bin/expiry", "/usr/bin/gpasswd", "/usr/bin/mount",
    "/usr/bin/newgrp", "/usr/bin/passwd", "/usr/bin/ssh-agent", "/usr/bin/su", "/usr/bin/umount",
    "/usr/lib/dbus-1.0/dbus-daemon-launch-helper", "/usr/lib/openssh/ssh-keysign",
    "/usr/lib/polkit-1/polkit-agent-helper-1", "/usr/sbin/unix_chkpwd", "/usr/bin/fusermount3",
}
NEEDED = """/usr/bin/nmcli /usr/sbin/NetworkManager /usr/sbin/wpa_supplicant /usr/sbin/dnsmasq /usr/sbin/iw /usr/sbin/nft
/usr/sbin/avahi-daemon /usr/share/dbus-1/system.d/avahi-dbus.conf /usr/bin/dbus-daemon /usr/lib/polkit-1/polkitd /usr/lib/systemd/systemd /usr/lib/systemd/systemd-timesyncd
/usr/lib/systemd/systemd-growfs /usr/bin/partx /usr/bin/findmnt /usr/bin/od /usr/bin/dd /usr/bin/apt-get /usr/bin/ping /usr/lib/systemd/systemd-hostnamed /usr/lib/systemd/systemd-shutdown /usr/libexec/nm-dispatcher
/usr/sbin/fsck.ext4 /usr/sbin/fsck.vfat /usr/sbin/sshd /usr/bin/ssh-keygen /usr/bin/sh /usr/sbin/init
/usr/lib/firmware/regulatory.db /usr/share/zoneinfo/Europe/Berlin""".split()
# Funkmodule: Zero W und 3B, Zero 2 W (zwei Ausführungen), 3B+
FIRMWARE = ["brcmfmac43430-sdio", "brcmfmac43436-sdio", "brcmfmac43436s-sdio", "brcmfmac43455-sdio"]
MODULES = ["spi-bcm2835", "spidev", "brcmfmac", "cfg80211", "nf_tables", "nft_masq", "vfat", "wireguard", "tun"]
FORBIDDEN = ["cloud-init", "sudo", "cron", "gcc", "bluez", "rpi-connect-lite", "userconf-pi"]
BOOT = "bootcode.bin start_cd.elf fixup_cd.dat kernel.img kernel7.img kernel8.img initramfs initramfs7 initramfs8 " \
       "bcm2708-rpi-zero-w.dtb bcm2710-rpi-3-b.dtb bcm2710-rpi-zero-2-w.dtb overlays"
# Kopfzeilen allein stehen auch in Programmen; erst mit Inhalt ist es ein Schlüssel.
SECRET = re.compile(
    rb"-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----\s{1,2}[A-Za-z0-9+/=]{40}|gh[pousr]_[A-Za-z0-9]{36}|github_pat_[A-Za-z0-9_]{40}"
    rb"|AKIA[0-9A-Z]{16}[^0-9A-Z]|\npsk=[^\n]{8}"
)


class Report:
    def __init__(self):
        self.bad = self.good = 0

    def __call__(self, ok, text, detail=""):
        if ok:
            self.good += 1
            print(f"  gut     {text}")
        else:
            self.bad += 1
            print(f"  FEHLER  {text}{': ' + str(detail) if detail != '' else ''}")


def elf_needs(path):
    """(Klasse, benötigte Bibliotheken) eines ELF-Programms, sonst None."""
    with open(path, "rb") as f:
        b = f.read()
    if b[:4] != b"\x7fELF" or b[4] != 1:
        return None
    phoff, = struct.unpack_from("<I", b, 28)
    size, count = struct.unpack_from("<HH", b, 42)
    heads = [struct.unpack_from("<6I", b, phoff + i * size) for i in range(count)]
    dyn = next(((o, n) for t, o, _, _, n, _ in heads if t == 2), None)
    if not dyn:
        return []
    tags = [struct.unpack_from("<II", b, dyn[0] + i) for i in range(0, dyn[1], 8)]
    strtab = next((v for t, v in tags if t == 5), None)
    base = next(strtab - v + o for t, o, v, _, n, _ in heads if t == 1 and v <= strtab < v + n)
    return [b[base + v : b.index(b"\0", base + v)].decode() for t, v in tags if t == 1]


def fsck_fat(path):
    if sys.platform == "darwin":
        out = subprocess.run(["hdiutil", "attach", "-readonly", "-nomount", "-imagekey", "diskimage-class=CRawDiskImage", path], capture_output=True, text=True).stdout
        disk = re.search(r"/dev/disk\d+", out)
        if not disk:
            return None
        try:
            return subprocess.run(["fsck_msdos", "-n", disk[0]], capture_output=True).returncode == 0
        finally:
            subprocess.run(["hdiutil", "detach", disk[0]], capture_output=True)
    found = shutil.which("fsck.fat", path="/usr/sbin:/sbin:/usr/bin")
    return subprocess.run([found, "-n", path], capture_output=True).returncode == 0 if found else None


def scan(image, forbidden, check, known):
    """Sucht im ganzen Image; Blöcke überlappen, damit nichts durchrutscht."""
    names = {"Ordner des Baurechners": str(pathlib.Path.home()), "Rechnername": platform.node().split(".")[0]}
    if getpass.getuser() not in ("root", "runner"):
        names["Nutzer des Baurechners"] = f"/{getpass.getuser()}/"
    words = {k: v.encode() for k, v in names.items() if len(v) > 5 and v not in ("localhost", "/root")}
    words |= {f"verbotener Text {i}": w.encode() for i, w in enumerate(forbidden, 1)}
    secrets, hits, tail, at = [], {}, b"", 0
    with open(image, "rb") as f:
        while piece := f.read(16 * MIB):
            if piece.count(0) == len(piece):
                tail, at = b"", at + len(piece)
                continue
            b = tail + piece
            secrets += [f"bei Byte {at - len(tail) + m.start()}" for m in SECRET.finditer(b) if m[0] not in known]
            for k, w in words.items():
                if k not in hits and (i := b.find(w)) >= 0:
                    hits[k] = f"bei Byte {at - len(tail) + i}"
            tail, at = b[-256:], at + len(piece)
    check(not secrets, "keine privaten Schlüssel, Tokens oder WLAN-Passwörter im ganzen Image", secrets[:5])
    for k in words:
        check(k not in hits, f"nicht enthalten: {k}", hits.get(k, ""))


def boot(data, check):
    fat = Fat32(data, 0)
    have = fat.entries()
    missing = [n for n in BOOT.split() if n not in have]
    check(not missing, "Startdateien für Zero W, 3B und Zero 2 W", missing)
    stray = [n for n in have if re.match(r"(ssh|user|meta-data|network-config|firstrun|wpa_supplicant|zuruecksetzen|custom\.toml)", n, re.I)]
    check(not stray, "keine Einrichtungsdateien auf der Boot-Partition", stray)
    config = fat.read("config.txt").decode().splitlines()
    for line in ("dtparam=spi=on", "auto_initramfs=1", "dtoverlay=disable-bt"):
        check(line in config, f"config.txt: {line}")
    cmd = fat.read("cmdline.txt").decode()
    check(cmd.count("\n") == 1 and " resize" not in cmd, "cmdline.txt: eine Zeile, ohne die Vergrößerung von Raspberry Pi OS", cmd)
    check("ieee80211_regdom=" in cmd, "cmdline.txt: WLAN-Land")
    check("cgroup_enable=memory" in cmd, "cmdline.txt: Speichergrenze der Dienste wirkt")
    check("console=serial" not in cmd, "cmdline.txt: keine serielle Konsole")
    disk = struct.pack(">I", struct.unpack_from("<I", MBR, 440)[0]).hex()
    check(f"root=PARTUUID={disk}-02 " in cmd, "cmdline.txt: passende Partition")
    return disk


def rootfs(fs, args, disk, check, work):
    tree = bau.Tree(fs)
    all_ = tree.all
    text = lambda p: fs.read(p).decode()

    def owner(path, uid, gid, mode):
        e = all_.get(path)
        check(e and (e.uid, e.gid, e.perm) == (uid, gid, mode), f"Rechte {path}", e and f"{e.uid}:{e.gid} {e.perm:o}")

    print("Konten")
    shadow = [l.split(":") for l in text("/etc/shadow").splitlines()]
    check(all(f[1][:1] in ("!", "*") for f in shadow), "kein Konto hat ein Passwort", [f[0] for f in shadow if f[1][:1] not in ("!", "*")])
    passwd = {l.split(":")[0]: l.split(":") for l in text("/etc/passwd").splitlines()}
    check([n for n, f in passwd.items() if f[2] == "0"] == ["root"], "nur root hat die Kennung 0")
    check(not [n for n, f in passwd.items() if 1000 <= int(f[2]) < 60000], "kein Benutzerkonto")
    check(set(passwd) == {f[0] for f in shadow}, "passwd und shadow passen zusammen")
    uid = int(passwd.get("eink", ["", "", "0"])[2])
    check(uid and passwd["eink"][6].endswith("nologin"), "Dienstkonto eink ohne Anmeldung")
    groups = {l.split(":")[0] for l in text("/etc/group").splitlines()}
    check({"spi", "gpio", "eink"} <= groups, "Gruppen spi, gpio und eink")

    print("Kennungen und Geheimnisse")
    for pattern, what in {
        r"/etc/ssh/ssh_host_.*": "keine SSH-Hostschlüssel",
        r".*/authorized_keys2?$|.*/\.(bash|python|lesshst).*history$|.*/\.lesshst$": "keine SSH-Schlüssel oder Verläufe",
        r"/etc/NetworkManager/system-connections/.+|/etc/netplan/.+|/etc/wpa_supplicant/.*\.conf$": "keine gespeicherten WLANs",
        r"/var/lib/NetworkManager/(?!NetworkManager\.state$).+": "keine Spuren von NetworkManager",
        r"/var/lib/systemd/(random-seed|credential\.secret|timesync/.+)|/var/lib/dbus/machine-id": "kein Zufallsstand, keine Rechnerkennung",
        r"/var/lib/eink/.+|/etc/eink/.+|/home/.+|/var/swap": "keine Daten, kein /home",
        r"/etc/ssl/private/.+|.*\.(p12|pfx)$": "keine TLS-Schlüssel",
        r"/var/lib/dhcp/.+\.leases|/var/log/journal/.+": "keine DHCP-Adressen, kein altes Protokoll",
    }.items():
        found = [p for p in all_ if re.fullmatch(pattern, p)]
        check(not found, what, found[:5])
    check(text("/etc/machine-id").strip() in ("", "uninitialized"), "machine-id entsteht beim ersten Start")
    logs = [p for p, e in all_.items() if p.startswith("/var/log/") and e.is_file and e.size]
    check(not logs, "Protokolle leer", logs[:5])

    print("Programm")
    links = fs.links(p for p in all_ if p == "/opt/eink/current")
    version = posixpath_name(links.get("/opt/eink/current", ""))
    check(bool(version) and f"/opt/eink/versions/{version}/eink" in all_, f"Version {version} ist eingespielt")
    base = fs.read("/usr/lib/eink/eink")
    check(base == fs.read(f"/opt/eink/versions/{version}/eink"), "Grundversion und eingespielte Version sind gleich")
    if args.programm:
        check(base == args.programm.read_bytes(), "Programm ist das übergebene")
    (work / "eink").write_bytes(base)
    keys = subprocess.run([bau.PACKAGING / "release/release.sh", "quelle"], capture_output=True, text=True).stdout.split()
    if args.ohne_updates:
        check("-dev" in version, "ohne Update-Schlüssel nur als Entwicklungsstand", version)
    else:
        check(bool(keys), "Root-Schlüssel stehen in EINK_UPDATE_CONFIG")
    # Was wirklich im Programm auf dem Image steht, nicht was der Bau bekommen sollte.
    found = re.findall(rb"eink-root-keys:([0-9a-f,]*);", base)
    inside = sorted({k for f in found for k in f.decode().split(",") if k})
    if not args.ohne_updates:
        check(bool(inside), "im Programm sind Root-Schlüssel eingebaut", "keine: Dieser Rahmen fände nie ein Update")
    check(inside == sorted(keys), "eingebaute Root-Schlüssel sind genau die der Schlüsseldatei", [k[:8] for k in inside])
    wanted = args.version or (bau.PACKAGING.parent / "VERSION").read_text().strip()
    check(version == wanted and wanted.encode() in base, f"Version des Images ist {wanted}", version)
    done = subprocess.run([sys.executable, bau.PACKAGING / "release/check_elf.py", "armv6", work / "eink", *keys], capture_output=True, text=True)
    check(done.returncode == 0, "Programm ist ARMv6, statisch und kennt den Update-Schlüssel", done.stderr.strip())
    for p in ("eink", "eink-boot", "eink-grow"):
        owner(f"/usr/lib/eink/{p}", 0, 0, 0o755)
    for source, (target, mode) in bau.SHARED.items():
        check(target in all_ and fs.read(target) == (bau.PACKAGING / source).read_bytes(), f"{source} wie im Repo")
        owner(target, 0, 0, mode)
    for p, mode in {"/opt/eink": 0o755, "/opt/eink/versions": 0o755, f"/opt/eink/versions/{version}/eink": 0o755, "/var/lib/eink": 0o700}.items():
        owner(p, uid, uid, mode)
    owner("/etc/eink", 0, 0, 0o700)
    owner("/etc/shadow", 0, 42, 0o640)
    owner("/root", 0, 0, 0o700)

    print("Dienste")
    enabled = {tuple(p.split("/")[-2:]) for p in all_ if re.fullmatch(bau.UNITS + r"/[^/]+\.(wants|requires)/[^/]+", p)}
    wanted = {(f"{t}.wants", u) for t, us in bau.WANTS.items() for u in us}
    check(enabled == wanted, "eingeschaltet ist genau das Vorgesehene", sorted(enabled ^ wanted))
    all_links = fs.links(p for p, e in all_.items() if e.is_link and p.startswith("/etc/systemd/"))
    dead = [p for p, t in all_links.items() if t != "/dev/null" and not tree.resolve(p)]
    check(not dead, "kein Dienstverweis zeigt ins Leere", dead)
    off = {posixpath_name(p) for p, t in all_links.items() if t == "/dev/null"}
    check(set(bau.MASKED) | set(bau.MASKED_GENERATORS) <= off, "Anmeldung, Erststart-Fragen und Systemupdates sind gesperrt")
    preset = [l for l in text("/etc/systemd/system-preset/00-eink.preset").splitlines() if l[:1].isalpha()]
    check(preset[-1:] == ["disable *"], "der erste Start schaltet nichts weiter ein")
    allowed = {l.split()[1] for l in preset if l.startswith("enable")}
    check({u for _, u in wanted} <= allowed, "Vorgaben passen zu den eingeschalteten Diensten", {u for _, u in wanted} - allowed)
    missing = []
    for unit in {u for _, u in wanted}:
        path = next((p for p in (f"{bau.UNITS}/{unit}", f"/usr/lib/systemd/system/{unit}") if p in all_), None)
        real = path and tree.resolve(path)
        if not real:
            missing.append(unit)
            continue
        for m in re.finditer(r"^Exec\w+=[-+!@:]*(\S+)", text(real), re.M):
            if m[1].startswith("/") and not tree.resolve(m[1]):
                missing.append(f"{unit}: {m[1]}")
    check(not missing, "jeder Dienst findet sein Programm", missing)

    print("Karte und Netz")
    fstab = text("/etc/fstab")
    check(f"PARTUUID={disk}-01" in fstab and f"PARTUUID={disk}-02" in fstab, "fstab passt zu den Partitionen")
    check(re.search(r"/boot/firmware\s+vfat\s+\S*\bro\b", fstab) and "noatime" in fstab, "Boot-Partition nur lesbar, noatime")
    check(not [p for p in all_ if p.startswith("/var/lib/eink-fernzugriff")], "kein Fernzugriff eingerichtet")
    rules = [text(p) for p in all_ if p.startswith("/usr/lib/udev/rules.d/99-com")]
    check(any('GROUP="spi"' in r and 'GROUP="gpio"' in r for r in rules), "Display ist für die Gruppen spi und gpio offen")
    journal = {}
    for p in sorted((p for p in all_ if re.fullmatch(r"/(etc|usr/lib)/systemd/journald\.conf\.d/[^/]+\.conf", p)), key=posixpath_name):
        journal.update(l.split("=", 1) for l in text(p).splitlines() if re.match(r"\w+=", l))
    check((journal.get("Storage"), journal.get("SystemMaxUse")) == ("persistent", "50M"), "Protokoll auf 50 MB begrenzt", journal)
    check("WirelessEnabled=true" in text("/var/lib/NetworkManager/NetworkManager.state"), "Funk ist an")
    check(not [p for p in all_ if p.startswith("/etc/modprobe.d/rfkill")], "keine Funksperre")
    check("address=/#/10.42.0.1" in text("/etc/NetworkManager/dnsmasq-shared.d/eink.conf"), "Hotspot leitet alle Namen um")
    shared = text("/etc/NetworkManager/dnsmasq-shared.d/eink.conf").splitlines()
    check("dhcp-optsfile=/run/eink/hotspot-dhcp" in shared and "dhcp-vendorclass=set:android,android-dhcp" in shared, "eigener Hotspot: Handys behalten ihre mobilen Daten")
    check("RuntimeDirectoryMode=0711" in text("/etc/systemd/system/eink.service"), "dnsmasq kommt an hotspot-dhcp")
    check("Mechanism=zram" in text("/etc/rpi/swap.conf.d/50-eink.conf"), "keine Auslagerungsdatei")
    # eink.local: Das Programm meldet den Namen über D-Bus bei avahi an, als Nutzer eink und ohne Zusatzpaket.
    avahi = text("/etc/avahi/avahi-daemon.conf")
    closed = re.findall(r"^\s*(?:enable-dbus\s*=\s*no|disable-(?:user-service-)?publishing\s*=\s*yes)\b.*", avahi, re.M)
    check(not closed, "avahi nimmt den Namen eink.local an", closed)
    default = re.search(r'<policy context="default">(.*?)</policy>', text("/usr/share/dbus-1/system.d/avahi-dbus.conf"), re.S)
    check(default and '<allow send_destination="org.freedesktop.Avahi"/>' in default[1], "der Dienst eink darf avahi fragen")
    check(re.search(r"^RestrictAddressFamilies=.*\bAF_UNIX\b", text("/etc/systemd/system/eink.service"), re.M), "der Dienst eink erreicht D-Bus")
    absent = [p for p in NEEDED if not tree.resolve(p)]
    check(not absent, "benötigte Programme und Dateien", absent)
    firmware = [n for n in FIRMWARE if not any(p.startswith(f"/usr/lib/firmware/brcm/{n}") and p.endswith(".bin") and tree.resolve(p) for p in all_)]
    check(not firmware, "WLAN-Firmware für Zero W, 3B, Zero 2 W", firmware)
    for kernel in [p for p, e in all_.items() if re.fullmatch(r"/usr/lib/modules/[^/]+", p) and e.is_dir]:
        have = {posixpath_name(p).split(".ko")[0].replace("_", "-") for p in all_ if p.startswith(kernel + "/") and ".ko" in p}
        builtin = {posixpath_name(l).split(".ko")[0].replace("_", "-") for l in text(kernel + "/modules.builtin").splitlines()}
        lack = [m for m in MODULES if m.replace("_", "-") not in have | builtin]
        check(not lack, f"Kernelmodule {posixpath_name(kernel)}", lack)

    print("Pakete und Rechte")
    packages = bau.stanzas(text("/var/lib/dpkg/status"))
    names = {n for n, *_ in packages}
    check(bau.closure(packages, names) == names, f"alle Abhängigkeiten der {len(names)} Pakete erfüllt")
    check(not names & set(FORBIDDEN), "keine überflüssigen Pakete", names & set(FORBIDDEN))
    special = {p for p, e in all_.items() if e.is_file and e.perm & 0o4000}
    check(special <= SETUID, "keine unerwarteten setuid-Programme", special - SETUID)
    loose = [p for p, e in all_.items() if not e.is_link and e.perm & 0o002 and not e.perm & 0o1000 and e.kind in (0o040000, 0o100000)]
    check(not loose, "nichts für alle beschreibbar", loose[:5])

    print("Bibliotheken")
    preload = text("/etc/ld.so.preload").split() if "/etc/ld.so.preload" in all_ else []
    lack = [p for t in preload for p in (t.replace("${PLATFORM}", x) for x in ("v6l", "v7l")) if not tree.resolve(p)]
    check(not lack, "vorab geladene Bibliotheken vorhanden", lack)
    libs = {posixpath_name(p) for p in all_ if ".so" in p and tree.resolve(p)}
    broken, count = [], 0
    # Einzeln unter Nummern statt als Ordner: macOS trennt Groß und klein nicht.
    code = [p for p, e in all_.items() if e.is_file and p.startswith("/usr/") and (e.perm & 0o111 or ".so" in p)]
    (work / "code").mkdir()
    fs.run([f"dump {ext4.quote(p)} {work}/code/{i}" for i, p in enumerate(code)])
    for i, name in enumerate(code):
        needs = elf_needs(work / "code" / str(i))
        if needs is None:
            continue
        count += 1
        broken += [f"{name} braucht {n}" for n in needs if n not in libs]
    check(count > 200 and not broken, f"{count} Programme und Bibliotheken finden alles", broken[:10])
    return sum(e.size for e in all_.values() if e.is_file)


def posixpath_name(p):
    return p.rsplit("/", 1)[-1]


def main():
    global MBR
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("image", type=pathlib.Path)
    p.add_argument("--verboten", type=pathlib.Path)
    p.add_argument("--programm", type=pathlib.Path)
    p.add_argument("--ohne-updates", action="store_true", help="Entwicklungsstand ohne Update-Schlüssel (bau.py --ohne-updates)")
    p.add_argument("--version", help="erwartete Version (Vorgabe: rust/VERSION)")
    args = p.parse_args()
    check = Report()
    with tempfile.TemporaryDirectory(dir=args.image.parent, prefix=".pruefung-") as tmp:
        work = pathlib.Path(tmp)
        image = args.image
        if image.suffix == ".xz":
            image = work / "image"
            with open(image, "wb") as f:
                subprocess.run(["xz", "-dc", str(args.image)], stdout=f, check=True)
        print("Partitionen")
        with open(image, "rb") as f:
            MBR = f.read(512)
            parts = [(MBR[446 + 16 * i + 4], *struct.unpack_from("<II", MBR, 446 + 16 * i + 8)) for i in range(4)]
            (k1, s1, n1), (k2, s2, n2), *_ = parts
            check([k for k, *_ in parts] == [0x0C, 0x83, 0, 0], "Boot- und Systempartition")
            check((s2 + n2) * 512 == image.stat().st_size, "Image endet mit der letzten Partition")
            f.seek(s1 * 512)
            fat = bytearray(f.read(n1 * 512))
            f.seek(s2 * 512)
            with open(work / "root.ext4", "wb") as g:
                bau.copy(f, g, n2 * 512)
                g.truncate(n2 * 512)
        (work / "boot.fat").write_bytes(fat)
        state = fsck_fat(str(work / "boot.fat"))
        check(state is not False, "Boot-Partition fehlerfrei" + (" (kein Prüfprogramm da)" if state is None else ""))
        done = subprocess.run([ext4.tool("e2fsck"), "-fn", str(work / "root.ext4")], capture_output=True, text=True)
        check(done.returncode == 0, "Dateisystem fehlerfrei", done.stdout[-300:])
        disk = boot(fat, check)
        fs = ext4.Ext4(work / "root.ext4")
        used = rootfs(fs, args, disk, check, work)
        # GnuTLS bringt öffentliche Schlüssel für seinen Selbsttest mit.
        lib = "/usr/lib/arm-linux-gnueabihf"
        known = {m[0] for p, e in fs.tree(lib).items() if e.is_file and "/libgnutls.so" in p for m in SECRET.finditer(fs.read(p))}
        print("Ganzes Image")
        words = args.verboten.read_text("utf8").splitlines() if args.verboten else []
        scan(image, [w.strip() for w in words if len(w.strip()) > 3], check, known)
    print(f"\n{check.good} gut, {check.bad} Fehler; {used // MIB} MiB Dateien")
    return 1 if check.bad else 0


if __name__ == "__main__":
    sys.exit(main())
