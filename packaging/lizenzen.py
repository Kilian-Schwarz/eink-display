#!/usr/bin/env python3
"""Sammelt die Lizenztexte aller Pakete, Schriften und Symbole, je Programm in
eine eigene Datei: eine für den Rahmen, eine für den Server.

Aufruf nach jeder Änderung an Cargo.lock:  python3 packaging/lizenzen.py
Braucht nur cargo (offline, Quellen aus dem lokalen Vorrat). Ein Test in
eink-web schlägt fehl, wenn in einer Datei ein Paket fehlt oder zu viel steht.
"""
import json
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
OFL_DISPLAY = ("Schriften auf dem Display", ROOT / "crates/eink-render/fonts/OFL.txt")
SURFACE = [("Schrift der Oberfläche", ROOT / "crates/eink-web/assets/css/fonts/OFL.txt"),
           ("Symbole der Oberfläche (Lucide)", ROOT / "crates/eink-web/assets/js/core/icons.LICENSE.txt")]
# Programm, Ziele, Datei, weitere Zeilen, fremde Dateien. Der Test liest die ersten beiden mit.
PROGRAMS = [
    ("eink-app", ["arm-unknown-linux-musleabihf", "aarch64-unknown-linux-musl"],
     ROOT / "crates/eink-web/assets/lizenzen.txt", [], [OFL_DISPLAY, *SURFACE, ("Mitgelieferte Bilder", ROOT / "crates/eink-core/bundled/CREDITS.md")]),
    ("eink-zentrale", ["x86_64-unknown-linux-musl", "aarch64-unknown-linux-musl"],
     ROOT / "crates/eink-zentrale/assets/portal/lizenzen.txt", ["  SQLite (in libsqlite3-sys): gemeinfrei"], SURFACE),
]
WANTED = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.I)
RULE = "=" * 72
MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in
all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""
# Fest eingebunden, aber kein Paket aus Cargo.lock.
BUILT_IN = [("Ansteuerung der Displays (Befehlsfolgen und Wellenform GRAY4_DEMO)", "Waveshare team, https://github.com/waveshareteam/e-Paper\n\n" + MIT),
            ("Wellenform GRAY4_FACTORY", "Copyright (c) 2026 Seeed Studio\n\n" + MIT),
            ("musl (C-Bibliothek)", "Copyright © 2005-2020 Rich Felker, et al.\n\n" + MIT),
            ("Rust (Standardbibliothek)", "Copyright (c) The Rust Project Contributors\n\n" + MIT)]


def cargo(*args):
    return subprocess.run(["cargo", *args, "--offline", "--locked"], cwd=ROOT, check=True, capture_output=True, text=True).stdout


def shipped(everything, crate, targets):
    """Pakete, deren Code im fertigen Programm dieser Crate landet. `cargo metadata`
    allein mischt die Merkmale aller Crates und nennt deshalb zu viel."""
    lines = set()
    for target in targets:
        lines.update(cargo("tree", "-p", crate, "-e", "normal", "--target", target, "--prefix", "none", "--format", "{p}").splitlines())
    names = {tuple(l.split()[:2]) for l in lines if l.strip()}
    return {p["id"]: p for p in everything if (p["name"], "v" + p["version"]) in names}


def texts(package):
    home = pathlib.Path(package["manifest_path"]).parent
    files = {f for f in home.rglob("*") if f.is_file() and WANTED.match(f.name) and f.suffix not in (".rs", ".toml", ".json", ".html")}
    if package.get("license_file"):
        files.add((home / package["license_file"]).resolve())
    out = []
    for f in sorted(files):
        body = f.read_text("utf-8", "replace").replace("\r\n", "\n").strip()
        if body and body not in out:
            out.append(body)
    return out


def write(everything, crate, targets, out_file, extra, files):
    parts = sorted(shipped(everything, crate, targets).values(), key=lambda p: (p["name"], p["version"]))
    known = {}   # Text -> Pakete
    missing = []
    for p in parts:
        own = texts(p)
        if not own:
            missing.append(p)
        for body in own:
            known.setdefault(body, []).append(f"{p['name']} {p['version']}")

    out = ["Lizenzen", "",
           "Dieses Programm steht unter der PolyForm Noncommercial License 1.0.0.", "Required Notice: Copyright 2026 Kilian Schwarz", "", "Es enthält fremde",
           "Programmteile, Schriften und Symbole. Deren Lizenzen stehen hier.", "",
           "Schriften: SIL Open Font License 1.1. Symbole der Oberfläche: Lucide, ISC-Lizenz.", "",
           "Programmteile:", ""]
    out += [f"  {p['name']} {p['version']}: {p['license'] or 'siehe Text'}" for p in parts]
    out += extra
    for title, path in [("Dieses Programm", ROOT / "LICENSE"), *files]:
        out += ["", RULE, title, RULE, "", path.read_text("utf-8").strip()]
    for title, body in BUILT_IN:
        out += ["", RULE, title, RULE, "", body]
    for body, users in known.items():
        out += ["", RULE, *users, RULE, "", body]
    if missing:
        out += ["", RULE, "Ohne eigenen Lizenztext im Paket", RULE, "",
                "Diese Pakete nennen ihre Lizenz nur mit Namen. Die Texte der genannten Lizenzen stehen oben.", ""]
        for p in missing:
            who = ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in p["authors"])
            out.append(f"  {p['name']} {p['version']}: {p['license']}{', ' + who if who else ''}")
    out_file.write_text("\n".join(out) + "\n", "utf-8")
    print(f"{crate}: {len(parts)} Pakete, {len(known)} Texte, ohne Text: {', '.join(p['name'] for p in missing) or 'keine'}, {out_file.stat().st_size // 1024} KB")


def main():
    everything = [p for p in json.loads(cargo("metadata", "--format-version", "1"))["packages"] if p["source"]]
    for program in PROGRAMS:
        # Der Server liegt in einem eigenen Projekt und fehlt hier vielleicht.
        if (ROOT / "crates" / program[0]).is_dir():
            write(everything, *program)


if __name__ == "__main__":
    main()
