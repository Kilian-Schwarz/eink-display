# E-Ink Display

Fotos, Kalender und Wetter auf einem Display, das wie bedrucktes Papier aussieht und nur beim Bildwechsel nennenswert Strom braucht. Gesteuert wird der Rahmen vom Handy aus, im eigenen WLAN und ohne Konto. Wo es kein Internet gibt, soll er sein eigenes WLAN aufmachen.

![Sechs Beispielseiten: Wetter, Foto mit Datum, Müllabfuhr, Uhr, Geburtstag, Essensplan](docs/bilder/beispiele.png)

**Es gibt noch keine fertige Version zum Herunterladen.** Das SD-Karten-Image ist gebaut und am Rechner geprüft, aber noch auf keinem Pi gestartet. Sobald das geklappt hat, liegt es unter [Releases](https://github.com/Kilian-Schwarz/eink-display/releases). [English version](README.en.md)

## Was du brauchst

| Teil | Unterstützt |
|---|---|
| Raspberry Pi | Zero W, Zero 2 W, 3B |
| Display | Waveshare 7,5 Zoll V2 (Schwarz-Weiß, 4 Graustufen) oder Waveshare 7,3 Zoll E (6 Farben) |
| Dazu | SD-Karte ab 4 GB, Netzteil ab 1,2 A |

Andere Displays derselben Größe sehen oft gleich aus und funktionieren trotzdem nicht. Schau vor dem Kauf auf die genaue Bezeichnung.

## Einrichten

1. Image aus den Releases mit dem Raspberry Pi Imager auf die SD-Karte schreiben.
2. Karte in den Pi, Netzteil anschließen, ein paar Minuten warten. Das Display zeigt zwei QR-Codes.
3. Beide nacheinander mit dem Handy scannen, Passwort festlegen, WLAN auswählen.
4. Handy zurück ins eigene WLAN, die Adresse vom Display öffnen, Fotos hochladen.

Ausführlich, auch für den Fall, dass etwas hakt: [docs/anleitung.md](docs/anleitung.md). Passwort vergessen? Steht dort auch; wegwerfen musst du nichts.

## Was er sonst noch kann

**Ohne Internet.** In der Gartenlaube oder bei Leuten ohne Internet sendet der Rahmen seinen eigenen Hotspot, und du verbindest das Handy direkt damit. Wetter, Nachrichten und Updates fehlen dann. Am echten Rahmen ist dieser Betrieb noch nicht getestet. [Mehr in der Anleitung](docs/anleitung.md#ohne-internet-betreiben).

**Uhr.** Auf dem Schwarz-Weiß-Display kann sie jede Minute weiterspringen, auf Wunsch auch mit Sekunden. Sekunden nutzen das Display stark ab; der Rahmen warnt dich vor dem Einschalten. [Was das bedeutet](docs/uhr-und-fotos.md).

**Fotos.** Dunkle Bilder kannst du aufhellen. Jedes Foto bekommt auf Wunsch einen Titel zum Wiederfinden und einen Text, der unten links im Bild steht.

**Von unterwegs.** Ein VPN (NetBird, Tailscale oder WireGuard) lässt sich in der Oberfläche einrichten. Der Zugriff über eine Zentrale, ganz ohne VPN, ist in Entwicklung. Die Seite des Rahmens dafür liegt schon im Quelltext, die Zentrale gehört nicht zu diesem Projekt.

## Welche Daten den Rahmen verlassen

Fotos und Einstellungen liegen auf der SD-Karte im Rahmen. Ins Internet geht er für das, was du einschaltest: Wetter, Kalender, Nachrichten. Der jeweilige Anbieter sieht dabei deine Internetadresse, beim Wetter auch den Ort. Nachts fragt der Rahmen bei GitHub nach einer neuen Version. Statistiken schickt er nicht. Die Verbindung zwischen Handy und Rahmen ist im eigenen WLAN nicht verschlüsselt; stell ihn deshalb nicht offen ins Internet.

## Lizenz

Der Quelltext ist einsehbar. Privat darfst du das Programm benutzen, ansehen und anpassen. Verkaufen oder geschäftlich nutzen geht nur nach Absprache, am einfachsten über ein [Issue](https://github.com/Kilian-Schwarz/eink-display/issues). Es gilt der Text der [PolyForm Noncommercial License 1.0.0](LICENSE). Fremde Teile stehen in [NOTICE](NOTICE), das Betriebssystem im SD-Image hat [eigene Lizenzen](docs/sd-image-lizenzen.md).

„E Ink“ ist eine Marke der E Ink Corporation. Dieses Projekt hat keine Verbindung zu ihr, auch nicht zu Waveshare oder Raspberry Pi.

## Für Entwickler

Bauen und Aufbau: [docs/technik.md](docs/technik.md). Mitmachen: [CONTRIBUTING.md](CONTRIBUTING.md). Sicherheitslücke gefunden: [SECURITY.md](SECURITY.md).
