"""Liest und ändert ein ext4-Dateisystem in einer Datei über debugfs.

Kein Mount, kein root, läuft auf macOS und Linux gleich.
"""
import os
import posixpath
import re
import shutil
import subprocess
import tempfile

EXTRA = ["/opt/homebrew/opt/e2fsprogs/sbin", "/usr/local/opt/e2fsprogs/sbin", "/usr/sbin", "/sbin"]
PATH = os.pathsep.join([os.environ.get("PATH", ""), *EXTRA])


def tool(name):
    # E2FSPROGS zeigt auf einen eigenen Bau, etwa in der CI.
    own = os.environ.get("E2FSPROGS")
    found = shutil.which(name, path=own + os.pathsep + PATH if own else PATH)
    if not found:
        raise SystemExit(f"{name} fehlt (e2fsprogs)")
    return found


def version():
    out = subprocess.run([tool("debugfs"), "-V"], capture_output=True, text=True).stderr
    return re.search(r"debugfs (\S+)", out)[1]


def quote(path):
    if '"' in path or "\n" in path:
        raise ValueError(f"nicht unterstützter Name: {path!r}")
    return f'"{path}"'


class Entry:
    __slots__ = ("ino", "mode", "uid", "gid", "size")

    def __init__(self, ino, mode, uid, gid, size):
        self.ino, self.mode, self.uid, self.gid, self.size = ino, mode, uid, gid, size

    kind = property(lambda s: s.mode & 0o170000)
    perm = property(lambda s: s.mode & 0o7777)
    is_dir = property(lambda s: s.kind == 0o040000)
    is_file = property(lambda s: s.kind == 0o100000)
    is_link = property(lambda s: s.kind == 0o120000)


class Ext4:
    def __init__(self, image, epoch=None):
        self.image = str(image)
        self.epoch = epoch
        self.env = dict(os.environ, LC_ALL="C", DEBUGFS_PAGER="cat", PAGER="cat")
        if epoch is not None:
            self.env.update(SOURCE_DATE_EPOCH=str(epoch), E2FSPROGS_FAKE_TIME=str(epoch))

    def run(self, commands, write=False):
        """Führt Befehle aus und liefert die Ausgabe je Befehl."""
        if not commands:
            return []
        with tempfile.NamedTemporaryFile("w", suffix=".debugfs", encoding="utf8") as f:
            f.write("\n".join(commands) + "\n")
            f.flush()
            done = subprocess.run(
                [tool("debugfs"), *(["-w"] if write else []), "-f", f.name, self.image],
                capture_output=True,
                env=self.env,
            )
        errors = [l for l in done.stderr.decode("utf8", "replace").splitlines() if l and not l.startswith("debugfs 1.")]
        if done.returncode or errors:
            raise SystemExit("debugfs: " + "; ".join(errors[:10] or [str(done.returncode)]))
        parts = re.split(rb"^debugfs: .*\n", done.stdout, flags=re.M)[1:]
        if len(parts) != len(commands):
            raise SystemExit(f"debugfs: {len(commands)} Befehle, {len(parts)} Antworten")
        return parts

    def tree(self, top="/"):
        """Alle Einträge unter `top` als {Pfad: Entry}."""
        found, level = {}, [top]
        while level:
            below = []
            for parent, out in zip(level, self.run([f"ls -p {quote(d)}" for d in level])):
                for line in out.decode("utf8", "surrogateescape").splitlines():
                    f = line.split("/")
                    if len(f) < 8 or f[5] in ("", ".", "..") or f[1] == "0":
                        continue
                    path = posixpath.join(parent, f[5])
                    e = Entry(int(f[1]), int(f[2], 8), int(f[3]), int(f[4]), int(f[6] or 0))
                    found[path] = e
                    if e.is_dir:
                        below.append(path)
            level = below
        return found

    def links(self, paths):
        """Ziele symbolischer Verweise."""
        paths = list(paths)
        out = {}
        for path, text in zip(paths, self.run([f"stat {quote(p)}" for p in paths])):
            m = re.search(rb'^Fast link dest: "(.*)"$', text, re.M)
            out[path] = m[1].decode("utf8", "surrogateescape") if m else self.read(path).decode()
        return out

    def times(self, paths):
        """mtime je Pfad in Sekunden."""
        paths = list(paths)
        out = self.run([f"stat {quote(p)}" for p in paths])
        return {p: int(re.search(rb"^\s*mtime: 0x([0-9a-f]+)", t, re.M)[1], 16) for p, t in zip(paths, out)}

    def read(self, path):
        with tempfile.TemporaryDirectory() as d:
            target = os.path.join(d, "x")
            self.run([f"dump {quote(path)} {target}"])
            with open(target, "rb") as f:
                return f.read()
