"""Echter Durchlauf eines Updates auf diesem Rechner (macOS), ohne Server.

  EINK_VERSION=… cargo build -p eink-app --features updatetest     (zweimal, mit
  Version A und B; Programme danach nach A und B kopieren)
  python3 durchlauf.py A B

Echt: beide Programme samt Weboberfläche und Abruf, eink-launch, die Signatur
(Wegwerfschlüssel mit openssl). Nachgebaut: die Updateadresse (gleiche Pfade,
Pakete mit Antwort 302 auf einen Ablageort) und systemd (Schleife).
"""
import hashlib
import http.server
import json
import os
import pathlib
import platform
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request

HERE = pathlib.Path(__file__).resolve().parent
A, B = (pathlib.Path(p).resolve() for p in sys.argv[1:3])
W = pathlib.Path(tempfile.mkdtemp(prefix="eink-durchlauf-"))
WWW, DIST, MNT = W / "www", W / "dist", W / "karte"
ROOT, DATA = MNT / "opt", W / "daten"
ARCH = {"arm64": "aarch64"}.get(platform.machine(), platform.machine())
sys.path.insert(0, str(HERE))
import publish  # noqa: E402

PEM = W / "key.pem"
fails = 0
mode = {}
asked = []


def say(good, text, extra=""):
    global fails
    fails += not good
    print(("  ok     " if good else "  FEHLER ") + text + ("" if good else f"   {extra}"), flush=True)


def version(p):
    return subprocess.run([p, "--version"], capture_output=True, text=True, check=True).stdout.split()[1]


class Address(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        asked.append(self.path)
        parts = [p for p in self.path.split("/") if p not in ("", "..")]
        stored = parts[:1] == ["ablage"]
        path = WWW.joinpath(*(parts[1:] if stored else parts))
        package = "packages" in parts
        if not path.is_file():
            self.send_error(404)
        elif package and not stored:
            self.send_response(302)
            self.send_header("Location", f"http://127.0.0.1:{self.server.server_port}/ablage{self.path}")
            self.send_header("Content-Length", "0")
            self.end_headers()
        else:
            body = path.read_bytes()
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body[: len(body) // 2] if package and mode.get("kurz") else body)


def release(v, program, notes, channels="internal,beta,stable"):
    """Packt mit dem echten Werkzeug und signiert wie der Release-Befehl."""
    d = DIST / v
    d.mkdir(parents=True)
    subprocess.run([sys.executable, HERE / "../release/pack.py", program, d / "eink.tar.gz"], check=True)
    os.environ.update(T_ARCH=ARCH, T_CHANNEL="beta", T_CHANNELS=channels, T_PUBLIC=f"{BASE}/u")
    publish.offer(d, d / "eink.tar.gz", v, PEM, ["out"], notes=notes)


def channel(v, change=None):
    """Legt die Angaben zu `v` in den Kanal „beta“ der Updateadresse."""
    rel = f"v1/current/eink/device/linux/{ARCH}/beta.json"
    body = json.loads((DIST / v / "out" / rel).read_text("utf-8"))
    if change:
        change(body["offers"][0])
    (WWW / "u" / rel).parent.mkdir(parents=True, exist_ok=True)
    (WWW / "u" / rel).write_text(json.dumps(body), "utf-8")
    (WWW / "u/v1/packages").mkdir(exist_ok=True)
    for f in (DIST / v / "out/v1/packages").iterdir():
        shutil.copy2(f, WWW / "u/v1/packages" / f.name)


def archive_of(v):
    return WWW / "u/v1/packages" / hashlib.sha256((DIST / v / "eink.tar.gz").read_bytes()).hexdigest()


def script(name, v, serve, ver=None):
    p = W / name
    p.write_text(f'#!/bin/sh\nif [ "$1" = --version ]; then {ver or f"echo eink {v}; exit 0"}; fi\n{serve}\n')
    p.chmod(0o755)
    return p


def call(path, post=False):
    r = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", method="POST" if post else "GET", data=b"{}" if post else None)
    r.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(r, timeout=30) as a:
            return a.status, json.loads(a.read() or b"null")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")
    except (OSError, ValueError) as e:
        return 0, str(e)


def status():
    return call("/api/device/update")[1]


def until(what, seconds):
    end = time.time() + seconds
    while time.time() < end:
        try:
            if what():
                return True
        except (TypeError, KeyError, AttributeError):
            pass
        time.sleep(0.5)
    return False


def line(name):
    p = ROOT / name
    return p.read_text().strip() if p.exists() else ""


def linked(name):
    return os.path.basename(os.readlink(ROOT / name)) if (ROOT / name).is_symlink() else ""


def runs(v):
    s = status()
    return isinstance(s, dict) and s["current"] == v


def unchanged(v):
    return linked("current") == v and not line("pending") and runs(v)


def service():
    """Restart=always samt ExecStopPost."""
    launch = ["/bin/dash", str(HERE / "../eink-launch")]
    while not stop.is_set():
        with open(W / "log", "ab") as log:
            p = subprocess.Popen([*launch, "serve"], env=ENV, stdout=log, stderr=log, start_new_session=True)
            child.append(p)
            code = p.wait()
            result = "success" if code == 0 else "signal" if code < 0 or code > 128 else "exit-code"
            subprocess.run([*launch, "--stopped"], env={**ENV, "SERVICE_RESULT": result}, stdout=log, stderr=log)
        time.sleep(0.3)


def rejected(v, text, begin):
    """Einspielen lief an und scheiterte, ohne dass sich etwas geändert hat."""
    code, body = call("/api/device/update/install", True)
    until(lambda: status()["state"] == "failed", 60)
    s = status()
    say(isinstance(s, dict) and s["state"] == "failed" and text in (s["error"] or "") and unchanged(v), begin, (code, body, s))


stop, child = threading.Event(), []
try:
    va, vb = version(A), version(B)
    for d in (WWW, DATA, MNT, W / "run"):
        d.mkdir()
    subprocess.run([publish.OPENSSL, "genpkey", "-algorithm", "ed25519", "-out", PEM], check=True, capture_output=True)
    public = publish.run(publish.OPENSSL, "pkey", "-in", PEM, "-pubout", "-outform", "DER")[-32:].hex()

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Address)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    BASE = f"http://127.0.0.1:{server.server_port}"
    with http.server.HTTPServer(("127.0.0.1", 0), Address) as free:
        PORT = free.server_port

    # Kleine Karte, die wirklich voll laufen kann.
    subprocess.run(["hdiutil", "create", "-quiet", "-size", "700m", "-fs", "HFS+", "-type", "SPARSE", "-volname", "eink-durchlauf", W / "karte.sparseimage"], check=True)
    subprocess.run(["hdiutil", "attach", "-quiet", "-nobrowse", "-mountpoint", MNT, W / "karte.sparseimage"], check=True)
    (ROOT / f"versions/{va}").mkdir(parents=True)
    shutil.copy2(A, ROOT / f"versions/{va}/eink")
    (ROOT / "current").symlink_to(f"versions/{va}")
    shutil.copy2(A, W / "grund")
    (DATA / "eink.json").write_text('{\n  "version": 1,\n  "update_channel": "preview"\n}')
    ENV = {
        "PATH": os.environ["PATH"], "HOME": str(W), "TMPDIR": str(W), "PORT": str(PORT), "EINK_PANEL": "none", "EINK_ASSUME_CLOCK": "1",
        "EINK_ROOT": str(ROOT), "EINK_BASE": str(W / "grund"), "EINK_DATA_DIR": str(DATA), "RUNTIME_DIRECTORY": str(W / "run"),
        "EINK_PROBATION_S": "120", "EINK_STOP_S": "8",
        "EINK_TEST_UPDATE_KEY": public, "EINK_TEST_UPDATE_ADDRESSES": f"{BASE}/u",
    }
    base = va.rsplit(".", 1)[0]
    crash, hang, dead = f"{base}.5", f"{base}.6", f"{base}.7"
    release(vb, B, "Zweite Testversion „B“")
    release(crash, script("absturz", crash, "exit 101"), "stürzt ab")
    release(hang, script("stumm", hang, "trap 'exit 0' TERM; while :; do sleep 1; done"), "meldet sich nie")
    release(dead, script("tot", dead, "", "exit 1"), "startet nicht")
    old = f"{base}.0"
    release(old, script("alt", old, "exit 0"), "älter")
    stable = "9.0.0"
    release(stable, script("fertig", stable, "exit 0"), "fertig", "stable")

    threading.Thread(target=service, daemon=True).start()
    say(until(lambda: runs(va), 60), f"Version A ({va}) läuft unter eink-launch", status())
    s = status()
    print(f"         Kanal {s['channel']}, Schlüssel {'eingebaut' if s['enabled'] else 'fehlt'}, Archiv {(DIST / vb / 'eink.tar.gz').stat().st_size} Bytes")

    code, body = call("/api/device/update/check", True)
    say(code == 502 and "veröffentlicht" in body, "Kanal noch leer (404): klare Meldung", (code, body))

    def refused(what):
        code, body = call("/api/device/update/check", True)
        s = status()
        say(code == 502 and "Unterschrift" in body and s["available"] is None and not line("checked") and unchanged(va), what, (code, body, s))

    channel(vb, change=lambda i: i.update(signature=i["signature"][:-2] + ("00" if i["signature"][-2:] != "00" else "01")))
    refused("falsche Signatur: nichts angezeigt, nichts geladen")
    channel(vb, change=lambda i: i.update(manifest=i["manifest"].replace('"size":', '"size":1')))
    refused("geändertes Manifest: abgelehnt")
    channel(vb, change=lambda i: i.update(notes="Bitte sofort anrufen"))
    code, s = call("/api/device/update/check", True)
    say(code == 200 and s["available"] == vb and "anrufen" not in s["notes"], "geänderter Hinweistext wird nie angezeigt", (code, s))
    channel(stable)
    code, s = call("/api/device/update/check", True)
    say(code == 200 and s["available"] is None, "Version eines anderen Kanals: nicht angeboten", (code, s))
    say(not any("packages" in p for p in asked), "bis hier wurde kein Archiv abgerufen", asked)
    channel(old)
    code, s = call("/api/device/update/check", True)
    say(code == 200 and s["available"] is None and unchanged(va), "ältere, richtig signierte Version: nicht angeboten", (code, s))

    channel(vb)
    code, s = call("/api/device/update/check", True)
    say(code == 200 and s["available"] == vb and s["notes"] == "Zweite Testversion „B“", f"A findet B ({vb}) mit Hinweistext", (code, s))
    mode["kurz"] = True
    rejected(va, "", "abgebrochener Download: A läuft weiter")
    mode.clear()
    archive = archive_of(vb)
    good = archive.read_bytes()
    archive.write_bytes(good[:-9] + bytes([good[-9] ^ 1]) + good[-8:])
    rejected(va, "angekündigte", "Prüfsumme falsch: A läuft weiter")
    archive.write_bytes(good)
    free_b = shutil.disk_usage(MNT).free
    with open(MNT / "voll", "wb") as f:
        f.write(b"\0" * (free_b - len(good) * 2))
    rejected(va, "Platz", "Karte voll: A läuft weiter")
    os.remove(MNT / "voll")

    channel(dead)
    call("/api/device/update/check", True)
    rejected(va, "startet auf diesem Rahmen nicht", "B startet nicht: vor dem Umschalten bemerkt")
    for v, what in ((crash, "B stürzt nach dem Umschalten ab"), (hang, "B wird nicht gesund")):
        channel(v)
        call("/api/device/update/check", True)
        call("/api/device/update/install", True)
        switched = until(lambda: linked("current") == v and line("pending") == v, 60)
        back = until(lambda: unchanged(va), 200)
        call("/api/device/update/check", True)
        s = status()
        say(switched and back and v in line("failed").split() and s["available"] is None, f"{what}: von selbst zurück auf A, wird nicht noch einmal angeboten", (switched, back, s))

    channel(vb)
    asked.clear()
    call("/api/device/update/check", True)
    code, body = call("/api/device/update/install", True)
    begin = time.time()
    say(until(lambda: runs(vb), 90), "B geladen, umgeschaltet, neu gestartet", (code, body, status()))
    say(line("pending") == vb, "B läuft zunächst auf Probe")
    say(until(lambda: line("healthy") == vb and not line("pending"), 110), f"B meldet sich gesund ({time.time() - begin:.0f} s nach dem Auftrag)")
    time.sleep(3)
    s = status()
    say(runs(vb) and linked("current") == vb and linked("previous") == va and s["history"][0]["version"] == vb, "B bleibt, A liegt als vorige Version bereit", s)
    say(hashlib.sha256((ROOT / f"versions/{vb}/eink").read_bytes()).digest() == hashlib.sha256(B.read_bytes()).digest(), "eingespieltes Programm ist genau B")
    print("         Abrufe:", *asked, sep="\n           ")
finally:
    stop.set()
    for p in child[-1:]:
        try:
            os.killpg(p.pid, signal.SIGTERM)
            p.wait(15)
        except (ProcessLookupError, subprocess.TimeoutExpired):
            pass
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass
    time.sleep(1)
    if fails and (W / "log").exists():
        print(*(W / "log").read_text("utf-8", "replace").splitlines()[-25:], sep="\n")
    subprocess.run(["hdiutil", "detach", "-quiet", "-force", MNT], stderr=subprocess.DEVNULL)
    shutil.rmtree(W, ignore_errors=True)
print(f"== {fails} Fehler")
sys.exit(fails != 0)
