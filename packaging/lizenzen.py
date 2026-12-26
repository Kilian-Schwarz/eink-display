#!/usr/bin/env python3
"""Sammelt die Lizenztexte aller Pakete, Schriften und Symbole in eine Datei.

Aufruf nach jeder Änderung an Cargo.lock:  python3 packaging/lizenzen.py
Braucht nur cargo (offline, Quellen aus dem lokalen Vorrat). Ein Test in
eink-web schlägt fehl, wenn ein Paket aus Cargo.lock hier fehlt.
"""
import json
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "crates/eink-web/assets/lizenzen.txt"
TARGETS = ["arm-unknown-linux-musleabihf", "aarch64-unknown-linux-musl"]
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


def metadata(target=None):
    cmd = ["cargo", "metadata", "--format-version", "1", "--offline", "--locked"]
    if target:
        cmd += ["--filter-platform", target]
    return json.loads(subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True).stdout)


def shipped():
    """Pakete, deren Code im fertigen Programm landet."""
    found = {}
    for target in TARGETS:
        meta = metadata(target)
        packages = {p["id"]: p for p in meta["packages"]}
        nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
        todo = list(meta["workspace_members"])
        seen = set()
        while todo:
            at = todo.pop()
            if at in seen:
                continue
            seen.add(at)
            if packages[at]["source"]:
                found[at] = packages[at]
            for dep in nodes[at]["deps"]:
                if any(k["kind"] is None for k in dep["dep_kinds"]):
                    todo.append(dep["pkg"])
    return found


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


def main():
    parts = shipped()
    names = lambda ps: sorted(f"{p['name']} {p['version']}" for p in ps)
    known = {}   # Text -> Pakete
    missing = []
    for p in sorted(parts.values(), key=lambda p: (p["name"], p["version"])):
        own = texts(p)
        if not own:
            missing.append(p)
        for body in own:
            known.setdefault(body, []).append(f"{p['name']} {p['version']}")
    everything = [p for p in metadata()["packages"] if p["source"]]
    other = names(p for p in everything if p["id"] not in parts)

    out = ["Lizenzen", "",
           "Dieses Programm steht unter der PolyForm Noncommercial License 1.0.0.", "Required Notice: Copyright 2026 Kilian Schwarz", "", "Es enthält fremde",
           "Programmteile, Schriften und Symbole. Deren Lizenzen stehen hier.", "",
           "Schriften: SIL Open Font License 1.1. Symbole der Oberfläche: Lucide, ISC-Lizenz.", "",
           "Programmteile:", ""]
    for p in sorted(parts.values(), key=lambda p: (p["name"], p["version"])):
        out.append(f"  {p['name']} {p['version']}: {p['license'] or 'siehe Text'}")
    own = [("Dieses Programm", ROOT / "LICENSE"),
           ("Schriften auf dem Display", ROOT / "crates/eink-render/fonts/OFL.txt"),
           ("Schrift der Oberfläche", ROOT / "crates/eink-web/assets/css/fonts/OFL.txt"),
           ("Symbole der Oberfläche (Lucide)", ROOT / "crates/eink-web/assets/js/core/icons.LICENSE.txt")]
    for title, path in own:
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
    out += ["", RULE, "Nicht im Programm", RULE, "",
            "Nur beim Bauen und Prüfen benutzt oder für andere Systeme:", ""]
    out += [f"  {n}" for n in other]
    OUT.write_text("\n".join(out) + "\n", "utf-8")
    print(f"{len(parts)} Pakete, {len(known)} Texte, ohne Text: {', '.join(names(missing)) or 'keine'}, {OUT.stat().st_size // 1024} KB")


if __name__ == "__main__":
    main()
