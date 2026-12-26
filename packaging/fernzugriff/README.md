# Fernzugriff

Richtet auf Wunsch ein VPN ein (NetBird, Tailscale oder WireGuard-Datei). Ab Werk aus.

| Datei | Ziel | Rechte |
|---|---|---|
| `eink-fernzugriff` | `/usr/lib/eink/` | 755 root |
| `schluessel/*` | `/usr/lib/eink/fernzugriff/schluessel/` | 644 root |
| `systemd/eink-fernzugriff@.service`, `systemd/eink-fernzugriff-start.service` | `/etc/systemd/system/` | 644 root |
| `51-eink-fernzugriff.rules` | `/etc/polkit-1/rules.d/` | 644 root |

Danach `systemctl daemon-reload` und `systemctl enable eink-fernzugriff-start.service`.
Heißt der Nutzer des Dienstes nicht `eink`, den Namen in der polkit-Regel ändern. Auf einem
vorhandenen Rahmen macht `install-bestand.sh --teil fernzugriff` alles davon. Fehlt
das Skript, zeigt der Rahmen einen vorhandenen Zugang nur an und bietet nichts an.

Schlüssel der Paketquellen (geprüft am 25.12.2026 gegen `InRelease` der Quellen):

    netbird    EFE3 7DF0 47DF 7CCD F1FC  54FA 83F7 9AD0 2977 8355
    tailscale  2596 A99E AAB3 3821 893C  0A79 458C A832 957F 5868

Wechselt ein Anbieter den Schlüssel, scheitert die Installation mit `signature`.
Dann den neuen Schlüssel hier ablegen, nicht die Prüfung lockern.

Test ohne Pi und ohne Netz: `sh test/test.sh` (auch mit `dash`).
