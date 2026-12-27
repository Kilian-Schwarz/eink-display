# Technik

[English](technical.md) · Deutsch

`cargo test --workspace` läuft auf Mac und Linux ohne Display. Oberfläche ausprobieren, die Bilder landen als PNG im Ordner:

```
cargo run -p eink-app -- serve --data /tmp/eink --port 5080 --panel png:/tmp/bild
```

Für den Pi braucht es `cargo-zigbuild` und Zig: `cargo zigbuild --locked --release -p eink-app --target arm-unknown-linux-musleabihf` (Zero W) oder `aarch64-unknown-linux-musl` (3B und Zero 2 W mit 64 Bit). Das Programm ist statisch gelinkt. Der Zero W versteht nur ARMv6; ein ARMv7-Befehl beendet das Programm, deshalb prüft `packaging/release/check_elf.py` jeden Bau.

| Crate | Aufgabe |
|---|---|
| `eink-app` | Programm, Hauptschleife |
| `eink-core` | Daten, Speicher, Einstellungen |
| `eink-image` | Fotos für wenige Farben aufbereiten |
| `eink-render` | Seiten zeichnen, Schriften |
| `eink-panel` | Ansteuerung der Displays |
| `eink-schedule` | Zeitplan |
| `eink-sources` | Wetter, Kalender, Nachrichten |
| `eink-device` | WLAN, Einrichtung, Updates |
| `eink-sync` | mehrere Rahmen gemeinsam |
| `eink-web` | Oberfläche und Schnittstelle |
| `eink-tunnel` | „Von unterwegs“: Protokoll und Rahmenseite der Leitung zum Server. Der Server selbst ist nicht dabei |

`packaging/` enthält Systemdienste, SD-Image und Veröffentlichung, `fixtures/` Beispieldaten für Tests. Ablauf eines Releases: [packaging/release/README.md](../packaging/release/README.md).
