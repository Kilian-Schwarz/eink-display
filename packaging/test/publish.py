"""Baut und signiert Antworten der Updateadresse für die Tests.

  publish.py WWW ARCHIV VERSION SCHLÜSSEL.pem BASIS[,BASIS…] [--als VERSION]

Jede BASIS ist ein Ordner unter WWW (etwa `u`), den server.py als Adresse
`http://127.0.0.1:PORT/u` ausliefert. `--als` weist im Manifest eine andere
Version aus, als signiert wurde (Fälschung). Die Umgebung bestimmt App, Teil,
Ziel, Kanal und die Adresse für die Ladeorte (`T_APP`, `T_COMPONENT`, `T_ARCH`,
`T_CHANNEL`, `T_PUBLIC`, `T_MIN`). Mit `--ziel` statt WWW/BASIS entsteht nur die
"""
import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import tempfile

PREFIX = b"mysvc/release/1\n"
OPENSSL = os.environ.get("OPENSSL") or ("/opt/homebrew/bin/openssl" if os.path.exists("/opt/homebrew/bin/openssl") else "openssl")


def number(version):
    m = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:-(dev|alpha|beta|rc)\.?(\d*))?", version)
    x, y, z, pre, n = m.groups()
    stage = 9999 if pre is None else {"dev": 0, "alpha": 2000, "beta": 4000, "rc": 6000}[pre] + int(n or 0)
    return ((int(x) * 1000 + int(y)) * 1000 + int(z)) * 10000 + stage


def run(*args, **kw):
    return subprocess.run(args, check=True, capture_output=True, **kw).stdout


def offer(www, archive, version, pem, bases, shown=None, notes="Test"):
    env = os.environ.get
    data = pathlib.Path(archive).read_bytes()
    sha = hashlib.sha256(data).hexdigest()
    app, component = env("T_APP", "eink"), env("T_COMPONENT", "device")
    arch, channel = env("T_ARCH", "x86_64"), env("T_CHANNEL", "stable")
    manifest = {
        "schema": 1, "app": app, "component": component, "platform": "linux", "arch": arch,
        "package_kind": "update", "version": version, "number": number(version), "min_number": int(env("T_MIN", "0")),
        "channels": env("T_CHANNELS", "internal,beta,stable").split(","), "kind": "feature", "created": "2027-01-01T00:00:00Z",
        "file_name": f"{app}-{version}.tar.gz", "size": len(data), "sha256": sha,
        "notes_sha256": hashlib.sha256(notes.encode()).hexdigest(),
    }
    text = json.dumps(manifest, separators=(",", ":"))
    with tempfile.TemporaryDirectory(prefix="eink-sign-") as tmp:
        msg = pathlib.Path(tmp) / "msg"
        msg.write_bytes(PREFIX + text.encode())
        signature = run(OPENSSL, "pkeyutl", "-sign", "-rawin", "-inkey", pem, "-in", msg).hex()
    public = run(OPENSSL, "pkey", "-in", pem, "-pubout", "-outform", "DER")[-32:]
    if shown:
        text = text.replace(f'"version":"{version}"', f'"version":"{shown}"').replace(str(number(version)), str(number(shown)))
    entry = {
        "manifest": text, "key_id": hashlib.sha256(public).hexdigest()[:16], "signature": signature,
        "percent": 100, "notes": notes,
        "locations": [f"{a}/v1/packages/{sha}" for a in env("T_PUBLIC", "").split(",") if a],
    }
    body = json.dumps({"schema": 1, "offers": [entry]})
    for base in bases:
        root = pathlib.Path(www) / base / "v1"
        current = root / "current" / app / component / "linux" / arch
        current.mkdir(parents=True, exist_ok=True)
        (root / "packages").mkdir(exist_ok=True)
        shutil.copyfile(archive, root / "packages" / sha)
        (current / f"{channel}.json").write_text(body)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    for name in ("www", "archive", "version", "pem", "bases"):
        p.add_argument(name)
    p.add_argument("--als")
    a = p.parse_args()
    offer(a.www, a.archive, a.version, a.pem, a.bases.split(","), a.als)
