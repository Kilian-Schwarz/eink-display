# Änderungen

Der Abschnitt einer Version wird beim Veröffentlichen zum Text des Releases.

## [Unveröffentlicht]

Erste Fassung in Rust, wird 2.0.0.

- Ein einziges Programm für Anzeige, Oberfläche und Zeitplan, auch für den Pi Zero W
- Displays: Waveshare 7,5 Zoll V2 mit 4 Graustufen, Waveshare 7,3 Zoll E mit 6 Farben
- Einrichten mit dem Handy über einen eigenen Hotspot
- Betrieb ohne Internet, nur mit dem eigenen Hotspot (am echten Rahmen noch nicht getestet)
- Uhr jede Minute oder, auf dem Schwarz-Weiß-Display, mit Sekunden. Sekunden nutzen das Display stark ab, deshalb fragt der Rahmen vorher nach
- Fotos sind auf die gemessenen Graustufen des Displays abgestimmt
- Fotos haben einen Titel und, getrennt davon, einen Text im Bild
- Dunkle Fotos hellt der Rahmen von selbst auf
- Wetter, Kalender und andere Angaben ändern sich auf dem Schwarz-Weiß-Display einzeln, ohne vollen Bildwechsel; auf Fotos und Grau warten sie auf den nächsten
- Zwei Rahmen lassen sich erst verbinden, wenn es am anderen erlaubt wurde
- Das WLAN zum Einrichten heißt `E-Ink-Display-…`. Schon eingerichtete Rahmen behalten Namen und Adresse
- „Von unterwegs“ ohne VPN, ab Werk aus. Der Server dafür ist ein eigenes, nicht öffentliches Projekt im Probebetrieb
- Fotos, Alben, Seiten aus Vorlagen, Zeitplan, Zähler, Wetter, Kalender
- Signierte Updates in der Nacht, mit Rückkehr zur alten Version, wenn die neue nicht startet
- Eine Uhr über Graustufen ändert nur ihre Ziffern, mit einer eigenen Wellenform (am Rahmen noch nicht gemessen)
