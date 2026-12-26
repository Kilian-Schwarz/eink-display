# Karte beschreiben und Rahmen einrichten

Alles, was auf der SD-Karte ist, wird dabei gelöscht. Du brauchst eine Karte ab 4 GB (besser 16 oder 32 GB), einen Kartenleser und das kostenlose Programm Raspberry Pi Imager von raspberrypi.com/software. Die Datei `bilderrahmen-….img.xz` so lassen, wie sie ist. Nicht entpacken.

## Am Computer

1. Karte einstecken, Imager öffnen.
2. Als Modell den Raspberry Pi wählen, der im Rahmen steckt, etwa „Raspberry Pi Zero“ für den Zero W.
3. Bei der Auswahl des Betriebssystems ganz nach unten gehen, „Eigenes Image“ (englisch „Use custom“) anklicken und die Datei auswählen.
4. Die SD-Karte als Ziel wählen. Schau auf Name und Größe: Eine externe Festplatte in dieser Liste würde genauso gelöscht.
5. Fragt der Imager nach Anpassungen wie WLAN oder Benutzername, ablehnen. Der Rahmen beachtet sie nicht.
6. Schreiben starten und warten, bis auch die Überprüfung fertig ist. Will Windows danach das Laufwerk „formatieren“, immer abbrechen.

## Am Rahmen

7. Rahmen vom Strom trennen, Karte einsetzen, Netzteil anschließen. Beim ersten Mal dauert es einige Minuten, bis etwas auf dem Display erscheint; der Zero W ist langsam. Gemessen ist die Zeit noch nicht.
8. Das Display zeigt zwei QR-Codes. Den linken mit der Handykamera scannen und dem WLAN des Rahmens beitreten. Meldet das Handy „kein Internet“, verbunden bleiben.
9. Meist öffnet sich die Einrichtung von selbst. Sonst den rechten Code scannen oder `http://10.42.0.1` eintippen.
10. Ein Passwort für den Rahmen festlegen, dann das eigene WLAN auswählen. Das Handy verliert dabei die Verbindung, das ist richtig so.
11. Auf dem Display steht jetzt die Adresse des Rahmens. Handy zurück ins eigene WLAN, Adresse öffnen, Fotos hochladen.

## Wenn etwas nicht klappt

- Strom weg beim ersten Start: einfach wieder einstecken, der Rahmen macht weiter.
- Nach 15 Minuten ist das Display noch leer: Netzteil prüfen (mindestens 1,2 A) und die Karte neu beschreiben, am besten eine andere.
- Falsches WLAN-Passwort eingegeben: Der Hotspot kommt nach kurzer Zeit wieder, das Display nennt den Grund.
- Neuer Router oder Adresse vergessen: Stecker dreimal hintereinander ziehen und wieder einstecken, dazwischen etwa eine Minute laufen lassen (nicht länger als zwei). Nach dem dritten Einstecken in Ruhe lassen, dann öffnet sich der Hotspot.
- Passwort des Rahmens vergessen: Karte in den Computer stecken und im Laufwerk „bootfs“ eine leere Datei `zuruecksetzen.txt` anlegen. Fotos und Seiten bleiben erhalten.

In 5 GHz sendet der Zero W nicht. Taucht dein WLAN in der Liste nicht auf, schalte am Router 2,4 GHz ein.
