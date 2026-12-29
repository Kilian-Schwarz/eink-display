# SD-Karten-Image

Ein Image für Pi Zero W, Pi 3B und Zero 2 W. Wer es auf eine Karte schreibt, richtet den Rahmen danach mit dem Handy ein, ohne Tastatur und ohne Terminal.

## Bauen

```
packaging/image/bau.py --programm eink --version 2.1.0 --ziel ausgabe
packaging/image/pruefen.py ausgabe/bilderrahmen-2.1.0.img.xz --programm eink --verboten ~/privat.txt
```

`eink` ist das Programm aus `eink-armv6.tar.gz` der signierten Veröffentlichung (`tar xzf …`). Nötig sind Python, `xz` und e2fsprogs 1.47.4 (`brew install e2fsprogs`), kein Docker und kein root. Etwa 8 GB freier Platz.

`privat.txt` enthält je Zeile einen Text, der nicht im Image stehen darf, etwa Namen, WLAN und Adressen. Die Datei gehört nicht ins Repo.

## Warum so

Grundlage ist das fertige Raspberry Pi OS Lite, festgelegt mit Datum und Prüfsumme in `basis.json`. `bau.py` ändert darin nur Dateien. pi-gen würde bei jedem Lauf die dann aktuellen Pakete aus dem Netz holen: Zwei Läufe ergäben nie dasselbe Image. Hier kommt aus gleicher Eingabe das gleiche Image heraus, und die Prüfsumme lässt sich auf einem zweiten Rechner nachrechnen.

Pakete, die nicht in `pakete.txt` stehen und von keinem gebraucht werden, entfallen. `pruefen.py` rechnet Abhängigkeiten und Bibliotheken danach noch einmal nach.

| Ordner | Inhalt |
|---|---|
| `root/` | Dateien, die so ins System kommen |
| `boot/` | Dateien der Boot-Partition |
| `starttest.sh` | startet das Image unter Linux in QEMU |
| `grow-test.sh` | prüft das Vergrößern beim ersten Start an einer nachgebauten Karte |
| `ANLEITUNG.md` | Karte beschreiben und einrichten, für Laien |

## Erster Start und Stromausfall

Raspberry Pi OS vergrößert die Karte mit dem Wort `resize` in `cmdline.txt` und gibt ihr dabei eine neue Kennung: erst in der Partitionstabelle, dann in `fstab`, dann in `cmdline.txt`. Fehlt dazwischen der Strom, findet der Kernel die Systempartition nie mehr. Darum steht `resize` hier nicht drin. `eink-grow` schreibt die Länge der Partition in einem einzigen Schreibvorgang, vergrößert danach das Dateisystem im Betrieb (mit Journal) und prüft beides bei jedem Start neu. Die Boot-Partition wird beim ersten Start gar nicht beschrieben. Der Preis: Alle Karten haben dieselbe Kennung in der Partitionstabelle, zwei davon gehören nicht gleichzeitig in einen Pi.

Eigen je Karte sind Rechnerkennung, SSH-Schlüssel (erst mit `ssh-schluessel.txt`) und Hotspot-Passwort. Der Name des Hotspots kommt aus der Seriennummer des Pi und bleibt deshalb auch mit neuer Karte gleich.

## Veröffentlichen

1. Version wie in `../release/README.md` bauen und mit `mysvc release` in den Kanal `beta` stellen.
2. `release.sh image <version>` baut das Image mit demselben armv6-Programm nach `dist/`. Ein zweiter Lauf mit `bau.py --roh` muss dieselbe Prüfsumme für `bilderrahmen-….img` ergeben. Der gepackten Datei sieht man das nicht an, xz packt je nach Fassung anders.
3. Image auf eine Karte schreiben und auf einem Zero W und einem 3B einrichten.
4. `mysvc release` lädt es als Paket der Art `install` mit hoch (`release.toml`); im Portal steht es dann zum Laden.

Neue Grundlage: Name, Adresse und beide Prüfsummen in `basis.json` ändern (`…img.xz.sha256` neben dem Download, `extract_sha256` in der Liste des Raspberry Pi Imager), dann bauen und prüfen. Das ist der einzige Weg, wie Sicherheitsupdates von Debian in neue Karten kommen; laufende Rahmen aktualisieren nur das Programm.

## Fehlersuche am Gerät

Den eigenen öffentlichen Schlüssel als `ssh-schluessel.txt` auf die Boot-Partition legen, dann `ssh root@<adresse>` und `journalctl -b`. Ohne die Datei läuft SSH nicht, und kein Konto hat ein Passwort.
