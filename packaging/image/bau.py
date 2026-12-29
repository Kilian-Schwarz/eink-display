#!/usr/bin/env python3
"""Baut das SD-Karten-Image aus dem offiziellen Raspberry Pi OS Lite.

  bau.py --programm eink-armv6 --version 2.1.0 --ziel ausgabe [--basis datei.img[.xz]]
         --url-ordner https://… (Ordner, in dem das Image zum Laden liegt)

Lädt die in basis.json festgelegte Grundlage (oder nimmt --basis), prüft ihre
Prüfsumme und ändert nur Dateien darin. Es läuft kein Programm aus dem Image und
nichts wird nachgeladen: gleiche Eingabe, gleiches Image. Braucht weder root
noch Docker, nur Python, xz und e2fsprogs in der Version aus basis.json.
"""
import argparse
import bisect
import datetime
import hashlib
import json
import os
import pathlib
import posixpath
import re
import shutil
import struct
import subprocess
import sys
import tempfile

import ext4
from fat import Fat32

HERE = pathlib.Path(__file__).resolve().parent
PACKAGING = HERE.parent
MIB = 1 << 20
# Frei auf dem Image, bis sich das Dateisystem beim ersten Start ausdehnt.
SPARE = 160 * MIB
UID = 980  # Nutzer und Gruppe eink
UNITS = "/etc/systemd/system"
MASKED = [
    # Kein Konto hat ein Passwort, eine Anmeldung wäre sinnlos.
    "getty@.service", "autovt@.service", "serial-getty@.service", "console-getty.service",
    # Fragt beim ersten Start an der Tastatur nach Sprache und Passwort.
    "systemd-firstboot.service",
    # Den Hostschlüssel erzeugt eink-boot, und nur, wenn SSH gewünscht ist.
    "regenerate_ssh_host_keys.service", "sshd-keygen.service", "sshswitch.service", "ssh.socket",
    # Das System wird nicht im Betrieb aktualisiert (p11a).
    "apt-daily.timer", "apt-daily-upgrade.timer", "apt-daily.service", "apt-daily-upgrade.service",
    "dpkg-db-backup.timer", "e2scrub_all.timer", "e2scrub_reap.service",
]
MASKED_GENERATORS = ["netplan", "systemd-ssh-generator"]
WANTS = {
    "multi-user.target": [
        "eink.service", "eink-boot.service", "eink-name.path", "eink-save.path", "NetworkManager.service",
        "wpa_supplicant.service", "avahi-daemon.service", "remote-fs.target",
        "eink-fernzugriff-start.service",
    ],
    "network-online.target": ["NetworkManager-wait-online.service"],
    "sockets.target": ["avahi-daemon.socket"],
    "sysinit.target": ["eink-grow.service", "systemd-pstore.service", "systemd-timesyncd.service"],
    "timers.target": ["eink-rescue.timer", "fstrim.timer"],
}

LIB = "/usr/lib/eink"
# Dateien aus packaging/, die auch install-bestand.sh verteilt: Quelle, Ziel, Rechte.
SHARED = {
    "eink-launch": (f"{LIB}/eink-launch", 0o755),
    "eink-rescue": (f"{LIB}/eink-rescue", 0o755),
    "systemd/eink.service": (f"{UNITS}/eink.service", 0o644),
    "systemd/eink-rescue.service": (f"{UNITS}/eink-rescue.service", 0o644),
    "systemd/eink-rescue.timer": (f"{UNITS}/eink-rescue.timer", 0o644),
    "systemd/eink-watchdog.conf": ("/etc/systemd/system.conf.d/eink-watchdog.conf", 0o644),
    "polkit/40-eink.rules": ("/etc/polkit-1/rules.d/40-eink.rules", 0o644),
    "avahi/eink.service": ("/etc/avahi/services/eink.service", 0o644),
    "journald/eink.conf": ("/etc/systemd/journald.conf.d/eink.conf", 0o644),
    # Fernzugriff: ab Werk aus, wird erst in der Oberfläche eingerichtet.
    "fernzugriff/eink-fernzugriff": (f"{LIB}/eink-fernzugriff", 0o755),
    "fernzugriff/schluessel/netbird.asc": (f"{LIB}/fernzugriff/schluessel/netbird.asc", 0o644),
    "fernzugriff/schluessel/tailscale.gpg": (f"{LIB}/fernzugriff/schluessel/tailscale.gpg", 0o644),
    "fernzugriff/systemd/eink-fernzugriff@.service": (f"{UNITS}/eink-fernzugriff@.service", 0o644),
    "fernzugriff/systemd/eink-fernzugriff-start.service": (f"{UNITS}/eink-fernzugriff-start.service", 0o644),
    "fernzugriff/51-eink-fernzugriff.rules": ("/etc/polkit-1/rules.d/51-eink-fernzugriff.rules", 0o644),
    # Sparsam ab Werk; das Skript zeigt den Zustand und nimmt es zurück.
    "energie/eink-energie": (f"{LIB}/energie/eink-energie", 0o755),
    "energie/90-eink-energie.sysctl.conf": ("/etc/sysctl.d/90-eink-energie.conf", 0o644),
    "energie/90-eink-energie.nm.conf": ("/etc/NetworkManager/conf.d/90-eink-energie.conf", 0o644),
}


def die(text):
    raise SystemExit(f"Fehler: {text}")


def say(text):
    print(text, flush=True)


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while piece := f.read(4 * MIB):
            h.update(piece)
    return h.hexdigest()


def run(*args, ok=(0,), **kw):
    done = subprocess.run([str(a) for a in args], capture_output=True, text=True, **kw)
    if done.returncode not in ok:
        die(f"{args[0]}: {done.stderr.strip() or done.stdout.strip()}")
    return done.stdout


# --- Pakete ----------------------------------------------------------------


def stanzas(status):
    """[(Name, Architektur, Felder, Text)] der eingerichteten Pakete."""
    out = []
    for text in status.split("\n\n"):
        f = dict(l.split(":", 1) for l in text.splitlines() if l[:1].strip() and ":" in l)
        f = {k: v.strip() for k, v in f.items()}
        if f.get("Status", "").endswith(" installed"):
            out.append((f["Package"], f["Architecture"], f, text))
    return out


def closure(packages, roots):
    """Die gewünschten Pakete samt allem, wovon sie abhängen."""
    fields = {name: f for name, _, f, _ in packages}
    provides = {}
    for name, f in fields.items():
        for p in [name, *f.get("Provides", "").split(",")]:
            provides.setdefault(p.split("(")[0].strip(), []).append(name)
    keep, todo = set(), list(roots)
    while todo:
        name = todo.pop(0)
        if name in keep:
            continue
        if name not in fields:
            die(f"Paket {name} fehlt in der Grundlage")
        keep.add(name)
        for group in ",".join(fields[name].get(k, "") for k in ("Pre-Depends", "Depends")).split(","):
            options = [re.split(r"[\s(:]", o.strip())[0] for o in group.split("|") if o.strip()]
            found = [p for o in options for p in provides.get(o, ())]
            if options and not found:
                die(f"{name} braucht {group.strip()}")
            if options and not keep & set(found):
                todo.append(found[0])
    return keep


def merged(path):
    """/bin, /sbin und /lib sind Verweise nach /usr."""
    return "/usr" + path if re.match(r"/(bin|sbin|lib)(/|$)", path) else path


class Tree:
    """Der geplante Zustand des Dateisystems."""

    def __init__(self, fs):
        self.fs = fs
        self.all = fs.tree()
        self.target = fs.links(p for p, e in self.all.items() if e.is_link)
        self.gone = set()
        self.sorted = sorted(self.all)

    def __contains__(self, path):
        return path in self.all and path not in self.gone

    def resolve(self, path, depth=0):
        """Echter Pfad, None wenn es ihn nicht gibt."""
        if depth > 40:
            return None
        done = "/"
        parts = [p for p in path.split("/") if p]
        for i, part in enumerate(parts):
            if part == "..":
                done = posixpath.dirname(done)
                continue
            here = posixpath.join(done, part)
            if here not in self:
                return None
            if here in self.target:
                rest = "/".join(parts[i + 1 :])
                return self.resolve(posixpath.normpath(posixpath.join(done, self.target[here], rest)), depth + 1)
            done = here
        return done

    def remove(self, top):
        """Entfernt eine Datei oder einen Ordner samt Inhalt."""
        if top not in self:
            return
        self.gone.add(top)
        if self.all[top].is_dir:
            i = bisect.bisect(self.sorted, top + "/")
            while i < len(self.sorted) and self.sorted[i].startswith(top + "/"):
                self.gone.add(self.sorted[i])
                i += 1


def purge(fs, tree):
    """Entfernt alle Pakete, die nicht in pakete.txt stehen und nicht gebraucht werden."""
    roots = re.sub(r"#.*", "", (HERE / "pakete.txt").read_text("utf8")).split()
    packages = stanzas(fs.read("/var/lib/dpkg/status").decode())
    keep = closure(packages, roots)
    info = "/var/lib/dpkg/info/"
    lists = {}
    for name, arch, _, _ in packages:
        lists[name] = next(p for p in (f"{info}{name}.list", f"{info}{name}:{arch}.list") if p in tree)
    texts = dict(zip(lists, fs.run([f"cat {ext4.quote(p)}" for p in lists.values()])))
    files = {n: {merged(l) for l in t.decode().splitlines() if l not in ("", "/.")} for n, t in texts.items()}
    kept = set().union(*(files[n] for n in keep))
    parents = {posixpath.dirname(p) for p in kept}
    infos = [p for p in tree.all if p.startswith(info)]
    before = {p for p in tree.target if tree.resolve(p)}
    for name in sorted(set(files) - keep):
        for path in files[name] - kept:
            if path not in tree:
                continue
            # Ein Ordner geht samt Inhalt, wenn kein bleibendes Paket ihn kennt.
            if not tree.all[path].is_dir or path not in parents:
                tree.remove(path)
        for path in infos:
            if re.split(r"[.:](?=[^.:]+$)", path[len(info) :])[0].split(":")[0] == name:
                tree.remove(path)
    lost = kept & tree.gone
    if lost:
        die(f"würde Dateien bleibender Pakete löschen: {sorted(lost)[:5]}")
    # Verweise, die jetzt ins Leere zeigen: Alternativen, eingeschaltete Dienste.
    while dangling := [p for p in before if p in tree and not tree.resolve(p) and p not in kept]:
        for path in dangling:
            tree.remove(path)
            tree.remove("/var/lib/dpkg/alternatives/" + posixpath.basename(path))
    say(f"Pakete: {len(keep)} von {len(packages)} bleiben")
    return "\n\n".join(t.strip("\n") for n, _, _, t in packages if n in keep) + "\n\n"


# --- Änderungen am Dateisystem ----------------------------------------------


class Plan:
    """Sammelt Dateien, Ordner und Verweise und schreibt sie in einem Zug."""

    def __init__(self, tree, epoch, folder):
        self.tree, self.epoch, self.folder = tree, epoch, folder
        self.commands, self.made, self.n = [], set(), 0

    def _attrs(self, path, kind, mode, owner):
        q = ext4.quote(path)
        self.commands += [f"sif {q} mode 0{kind | mode:o}", f"sif {q} uid {owner}", f"sif {q} gid {owner}"]
        self.commands += [f"sif {q} {t} @{self.epoch}" for t in ("atime", "ctime", "mtime", "crtime")]

    def folder_(self, path, mode=0o755, owner=0):
        if path in self.made or path in self.tree:
            return
        if path != "/":
            self.folder_(posixpath.dirname(path))
        self.commands.append(f"mkdir {ext4.quote(path)}")
        self._attrs(path, 0o040000, mode, owner)
        self.made.add(path)

    def _clear(self, path):
        self.folder_(posixpath.dirname(path))
        if path in self.made:
            die(f"{path} doppelt")
        if path in self.tree:
            self.commands.append(f"rm {ext4.quote(path)}")
        self.made.add(path)

    def file(self, path, content, mode=None, owner=0):
        old = self.tree.all.get(path) if path in self.tree else None
        self._clear(path)
        self.n += 1
        source = self.folder / str(self.n)
        source.write_bytes(content if isinstance(content, bytes) else content.encode())
        folder, name = posixpath.split(path)
        self.commands += [f"cd {ext4.quote(folder)}", f"write {source} {ext4.quote(name)}", "cd /"]
        # Ersetzte Dateien behalten Rechte und Besitzer.
        self._attrs(path, 0o100000, mode if mode is not None else old.perm if old else 0o644, old.uid if old else owner)
        if old and old.gid != old.uid:
            self.commands.append(f"sif {ext4.quote(path)} gid {old.gid}")

    def link(self, path, target, owner=0):
        self._clear(path)
        self.commands.append(f"symlink {ext4.quote(path)} {ext4.quote(target)}")
        self._attrs(path, 0o120000, 0o777, owner)


def accounts(fs, plan):
    """Nutzer pi weg, Nutzer eink dazu, beides ohne Anmeldung."""
    def lines(path, drop=True):
        rows = fs.read(path).decode().splitlines()
        return [r for r in rows if not (drop and r.startswith("pi:"))]

    passwd, group = lines("/etc/passwd"), lines("/etc/group")
    if any(r.split(":")[2] == str(UID) for r in passwd + group):
        die(f"Kennung {UID} ist schon vergeben")
    days = plan.epoch // 86400
    members = lambda r: re.sub(r"(?<=[:,])pi(,|$)", "", r).rstrip(",")
    plan.file("/etc/passwd", "\n".join([*passwd, f"eink:x:{UID}:{UID}:E-Ink-Bilderrahmen:/var/lib/eink:/usr/sbin/nologin", ""]))
    plan.file("/etc/shadow", "\n".join([*lines("/etc/shadow"), f"eink:!*:{days}::::::", ""]))
    plan.file("/etc/group", "\n".join([*map(members, group), f"eink:x:{UID}:", ""]))
    plan.file("/etc/gshadow", "\n".join([*map(members, lines("/etc/gshadow")), "eink:!*::", ""]))
    for path in ("/etc/subuid", "/etc/subgid"):
        plan.file(path, "".join(r + "\n" for r in lines(path)))


def services(tree, plan):
    """Genau die Dienste aus WANTS sind eingeschaltet."""
    for path in list(tree.all):
        if path in tree and re.fullmatch(UNITS + r"/[^/]+\.(wants|requires)/[^/]+", path):
            tree.remove(path)
    for target, units in WANTS.items():
        for unit in units:
            own = f"{UNITS}/{unit}"
            plan.link(f"{UNITS}/{target}.wants/{unit}", own if own in plan.made else f"/usr/lib/systemd/system/{unit}")
    for unit in MASKED:
        plan.link(f"{UNITS}/{unit}", "/dev/null")
    for name in MASKED_GENERATORS:
        plan.link(f"/etc/systemd/system-generators/{name}", "/dev/null")


def rootfs(image, args, epoch, work):
    fs = ext4.Ext4(image, epoch)
    tree = Tree(fs)
    status = purge(fs, tree)
    for path in tree.all:
        if re.match(r"/var/cache/apt/.*\.bin$|/var/lib/apt/lists/.|/var/lib/dpkg/.*-old$|/var/cache/debconf/.*-old$", path):
            if tree.all[path].is_file:
                tree.remove(path)
    for path in ("/home/pi", "/etc/modprobe.d/rfkill_default.conf", "/var/lib/systemd/rfkill", "/etc/motd", "/var/lib/systemd/timesync/clock"):
        tree.remove(path)

    (work / "neu").mkdir()
    plan = Plan(tree, epoch, work / "neu")
    plan.file("/var/lib/dpkg/status", status)
    accounts(fs, plan)
    for source in sorted((HERE / "root").rglob("*")):
        if source.is_file() and source.name != ".DS_Store":
            mode = 0o755 if source.stat().st_mode & 0o100 else 0o644
            plan.file("/" + source.relative_to(HERE / "root").as_posix(), source.read_bytes(), mode)

    program = args.programm.read_bytes()
    for source, (target, mode) in SHARED.items():
        plan.file(target, (PACKAGING / source).read_bytes(), mode)
    for name in ("90-eink-energie.sysctl.conf", "90-eink-energie.nm.conf"):
        plan.file(f"{LIB}/energie/{name}", (PACKAGING / "energie" / name).read_bytes())
    plan.file("/usr/lib/eink/eink", program, 0o755)
    plan.file("/usr/lib/eink/image.json", json.dumps({"version": args.version, "basis": BASE["name"], "xz_sha256": BASE["xz_sha256"]}, indent=1) + "\n")

    # Gehört dem Dienst, damit er sich selbst aktualisieren kann.
    for folder in ("/opt/eink", "/opt/eink/versions", f"/opt/eink/versions/{args.version}"):
        plan.folder_(folder, 0o755, UID)
    plan.file(f"/opt/eink/versions/{args.version}/eink", program, 0o755, UID)
    plan.link("/opt/eink/current", f"versions/{args.version}", UID)
    plan.folder_("/var/lib/eink", 0o700, UID)
    plan.folder_("/etc/eink", 0o700)

    fstab = fs.read("/etc/fstab").decode()
    # Boot-Partition nur lesbar: Ein Stromausfall kann sie nicht beschädigen.
    fstab, a = re.subn(r"(/boot/firmware\s+vfat\s+)defaults(\s)", r"\1defaults,ro,nofail,umask=0077\2", fstab)
    fstab, b = re.subn(r"(\s/\s+ext4\s+)defaults,noatime(\s)", r"\1defaults,noatime,commit=60\2", fstab)
    if (a, b) != (1, 1):
        die("/etc/fstab der Grundlage sieht anders aus als erwartet")
    plan.file("/etc/fstab", fstab)
    # Ohne WLAN-Land und mit dieser Sperre bliebe der Funk aus.
    plan.file("/var/lib/NetworkManager/NetworkManager.state", "[main]\nWirelessEnabled=true\n")
    plan.link("/etc/localtime", "/usr/share/zoneinfo/Europe/Berlin")
    plan.file("/etc/timezone", "Europe/Berlin\n")
    plan.file("/etc/resolv.conf", "")
    plan.file("/etc/machine-id", "uninitialized\n")
    # Uhr startet ohne Netz beim Stand des Images statt Jahre davor.
    plan.file("/usr/lib/clock-epoch", "")
    # Sonst baut der erste Start Hardwareliste und Zwischenspeicher neu auf.
    for path in ("/etc/.updated", "/var/.updated"):
        plan.file(path, f"TIMESTAMP_NSEC={epoch * 10**9}\n")
    services(tree, plan)

    deepest = sorted(tree.gone, key=lambda p: (-p.count("/"), p))
    fs.run([f"rmdir {ext4.quote(p)}" if tree.all[p].is_dir else f"rm {ext4.quote(p)}" for p in deepest], write=True)
    fs.run([*plan.commands, *(f"sif /usr {t} @{epoch}" for t in ("mtime", "ctime"))], write=True)

    env = fs.env
    run(ext4.tool("e2fsck"), "-fy", image, ok=(0, 1), env=env)
    # -M rechnet großzügig; erst so klein wie möglich, dann etwas Luft.
    run(ext4.tool("resize2fs"), "-M", image, env=env)
    head = run(ext4.tool("dumpe2fs"), "-h", image, env=env)
    blocks = int(re.search(r"^Block count:\s+(\d+)", head, re.M)[1])
    size = -(-(blocks * 4096 + SPARE) // (4 * MIB)) * 4 * MIB
    with open(image, "r+b") as f:
        f.truncate(size)
    run(ext4.tool("resize2fs"), image, env=env)
    run(ext4.tool("e2fsck"), "-fy", image, ok=(0, 1), env=env)
    # Kopiert nur belegte Blöcke: Reste gelöschter Dateien bleiben zurück.
    clean = work / "sauber.ext4"
    run(ext4.tool("e2image"), "-ra", image, clean, env=env)
    with open(clean, "r+b") as f:
        f.truncate(size)
    run(ext4.tool("e2fsck"), "-fn", clean, env=env)
    return clean, size


def boot(data, disk, epoch):
    fat = Fat32(data, epoch)
    for name in ("user-data", "meta-data", "network-config"):
        fat.remove(name)
    for name in ("config.txt", "cmdline.txt", "LIESMICH.txt"):
        text = (HERE / "boot" / name).read_text("utf8").replace("@DISK@", disk)
        # Notepad zeigt nur mit CRLF und BOM Zeilen und Umlaute sicher richtig.
        fat.write(name, text.replace("\n", "\r\n").encode("utf-8-sig") if name.startswith("LIES") else text.encode())
    fat.finish()


# --- Ablauf ------------------------------------------------------------------


def base_image(given, work):
    if given and given.suffix == ".img":
        if sha256(given) != BASE["img_sha256"]:
            die("Prüfsumme der Grundlage stimmt nicht")
        return given
    xz = given or work / "basis.img.xz"
    if not given:
        say(f"lade {BASE['url']}")
        run("curl", "-sSfL", "--proto", "=https", "-o", xz, BASE["url"])
    if sha256(xz) != BASE["xz_sha256"]:
        die("Prüfsumme der Grundlage stimmt nicht")
    raw = work / "basis.img"
    with open(raw, "wb") as f:
        subprocess.run(["xz", "-dc", str(xz)], stdout=f, check=True)
    if sha256(raw) != BASE["img_sha256"]:
        die("Prüfsumme der ausgepackten Grundlage stimmt nicht")
    return raw


def copy(source, target, length):
    while length:
        piece = source.read(min(4 * MIB, length))
        if not piece:
            die("Datei zu kurz")
        # Nullen überspringen, die Lücke liest sich als Nullen.
        if piece.count(0) == len(piece):
            target.seek(len(piece), 1)
        else:
            target.write(piece)
        length -= len(piece)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--programm", type=pathlib.Path, required=True)
    p.add_argument("--version", default=(PACKAGING.parent / "VERSION").read_text().strip())
    p.add_argument("--ziel", type=pathlib.Path, required=True)
    p.add_argument("--basis", type=pathlib.Path)
    p.add_argument("--url-ordner", default="", help="für die Liste des Raspberry Pi Imager; {version} wird ersetzt")
    p.add_argument("--datum", type=int, help="Zeitstempel im Image (Vorgabe: Datum der Grundlage)")
    p.add_argument("--ohne-updates", action="store_true", help="nur für -dev: ohne Update-Schlüssel, das Image holt nie Updates")
    p.add_argument("--roh", action="store_true", help="nicht packen")
    args = p.parse_args()
    if not re.fullmatch(r"\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?", args.version):
        die("unbrauchbare Version")
    if ext4.version() != BASE["e2fsprogs"]:
        die(f"e2fsprogs {ext4.version()} statt {BASE['e2fsprogs']}: Das Image wäre nicht vergleichbar")
    if args.version.encode() not in args.programm.read_bytes():
        die(f"das Programm ist nicht Version {args.version}")
    # Ohne Schlüssel nähme der Rahmen nie ein Update an; check_elf prüft, dass
    # genau die Schlüssel aus dem Quelltext im Programm stehen.
    keys = subprocess.run([PACKAGING / "release/release.sh", "quelle"], capture_output=True, text=True).stdout.split()
    if args.ohne_updates and "-dev" not in args.version:
        die("--ohne-updates gibt es nur für Entwicklungsstände")
    if not keys and not args.ohne_updates:
        die("kein Update-Schlüssel (EINK_UPDATE_CONFIG)")
    run(sys.executable, PACKAGING / "release/check_elf.py", "armv6", args.programm, *keys)
    date = BASE["name"][:10]
    epoch = args.datum or int(datetime.datetime.fromisoformat(date + "T12:00:00+00:00").timestamp())
    args.ziel.mkdir(parents=True, exist_ok=True)
    out = args.ziel / f"bilderrahmen-{args.version}.img"

    with tempfile.TemporaryDirectory(dir=args.ziel, prefix=".bau-") as tmp:
        work = pathlib.Path(tmp)
        raw = base_image(args.basis, work)
        with open(raw, "rb") as f:
            mbr = bytearray(f.read(512))
            kinds = [(mbr[446 + 16 * i + 4], *struct.unpack_from("<II", mbr, 446 + 16 * i + 8)) for i in range(4)]
            (k1, s1, n1), (k2, s2, n2), *rest = kinds
            if (k1, k2) != (0x0C, 0x83) or any(r != (0, 0, 0) for r in rest):
                die("unerwartete Partitionen in der Grundlage")
            f.seek(0)
            lead = f.read(s1 * 512)
            fat = bytearray(f.read(n1 * 512))
            f.seek(s2 * 512)
            with open(work / "root.ext4", "wb") as g:
                shutil.copyfileobj(f, g, 4 * MIB)
        if s1 + n1 != s2:
            die("Lücke zwischen den Partitionen")
        os.truncate(work / "root.ext4", n2 * 512)
        if raw != args.basis:
            raw.unlink()
        say("Dateisystem")
        clean, size = rootfs(work / "root.ext4", args, epoch, work)
        say("Boot-Partition")
        boot(fat, struct.pack(">I", struct.unpack_from("<I", mbr, 440)[0]).hex(), epoch)
        struct.pack_into("<I", mbr, 446 + 16 + 12, size // 512)
        with open(work / "fertig.img", "wb") as g, open(clean, "rb") as f:
            g.write(mbr + lead[512:])
            g.write(fat)
            copy(f, g, size)
            g.truncate(s2 * 512 + size)
        os.replace(work / "fertig.img", out)
    digest = sha256(out)
    say(f"{out.name}: {out.stat().st_size // MIB} MiB, sha256 {digest}")
    if args.roh:
        return
    say("packen")
    run("xz", "-kf", "-6", "-T2", "--block-size=24MiB", out)
    packed = out.with_suffix(".img.xz")
    # Eigene Liste für den Raspberry Pi Imager (Einstellungen, eigene Quelle).
    entry = {
        "name": f"Paper Pictures {args.version}",
        "description": "Bilder und Seiten auf einem E-Ink Display. Einrichten per Handy, ohne Tastatur.",
        "icon": "https://downloads.raspberrypi.com/raspios_armhf/Raspberry_Pi_OS_(32-bit).png",
        "url": (args.url_ordner.format(version=args.version) + "/" if args.url_ordner else "") + packed.name,
        "extract_size": out.stat().st_size,
        "extract_sha256": digest,
        "image_download_size": packed.stat().st_size,
        "image_download_sha256": sha256(packed),
        "release_date": datetime.datetime.fromtimestamp(epoch, datetime.timezone.utc).strftime("%Y-%m-%d"),
        "init_format": "none",
        "devices": ["pi1-32bit", "pi2-32bit", "pi3-32bit"],
    }
    (args.ziel / "os_list.json").write_text(json.dumps({"os_list": [entry]}, ensure_ascii=False, indent=2) + "\n", "utf8")
    names = [out.name, packed.name, "os_list.json"]
    (args.ziel / "SHA256SUMS-image").write_text("".join(f"{sha256(args.ziel / n)}  {n}\n" for n in names))
    say(f"fertig: {packed} ({packed.stat().st_size // MIB} MiB)")


BASE = json.loads((HERE / "basis.json").read_text("utf8"))
if __name__ == "__main__":
    main()
