# E-Ink Display: Karte beschreiben und Rahmen einrichten

[English](guide.md) · Deutsch

Passwort vergessen? Weiter unten unter „Passwort vergessen“, dafür brauchst du nur den Stecker.

Zum Einrichten brauchst du eine Karte ab 4 GB (besser 16 oder 32 GB), einen Kartenleser und das kostenlose Programm Raspberry Pi Imager von raspberrypi.com/software. Die Datei `bilderrahmen-….img.xz` so lassen, wie sie ist. Nicht entpacken. Alles, was bisher auf der Karte ist, wird gelöscht.

## Am Computer

1. Karte einstecken, Imager öffnen.
2. Als Modell den Raspberry Pi wählen, der im Rahmen steckt, etwa „Raspberry Pi Zero“ für den Zero W.
3. Bei der Auswahl des Betriebssystems ganz nach unten gehen, „Eigenes Image“ (englisch „Use custom“) anklicken und die Datei auswählen.
4. Die SD-Karte als Ziel wählen. Schau auf Name und Größe: Eine externe Festplatte in dieser Liste würde genauso gelöscht.
5. Fragt der Imager nach Anpassungen wie WLAN oder Benutzername, ablehnen. Der Rahmen beachtet sie nicht.
6. Schreiben starten und warten, bis auch die Überprüfung fertig ist. Will Windows danach das Laufwerk „formatieren“, immer abbrechen.

## Am Rahmen

7. Rahmen vom Strom trennen, Karte einsetzen, Netzteil anschließen. Beim ersten Mal dauert es einige Minuten, bis etwas auf dem Display erscheint. Ist es nach 15 Minuten noch leer, hilft der letzte Abschnitt.
8. Das Display zeigt zwei QR-Codes. Den linken mit der Handykamera scannen und dem WLAN des Rahmens beitreten. Meldet das Handy „kein Internet“, verbunden bleiben.
9. Meist öffnet sich die Einrichtung von selbst. Sonst den rechten Code scannen oder `http://10.42.0.1` eintippen.
10. Ein Passwort für den Rahmen festlegen, dann das eigene WLAN auswählen. Das Handy verliert dabei die Verbindung, das ist richtig so.
11. Auf dem Display steht jetzt die Adresse des Rahmens. Handy zurück ins eigene WLAN, Adresse öffnen, Fotos hochladen.

## Ohne Internet betreiben

Dieser Betrieb ist am echten Rahmen noch nicht getestet. Rechne damit, dass etwas hakt.

Wer den Rahmen in eine Gartenlaube oder zu jemandem ohne Internet stellt, braucht kein WLAN: Der Rahmen sendet dann dauerhaft seinen eigenen Hotspot, also ein kleines WLAN nur für ihn. Fotos, Seiten und Wochenplan funktionieren wie sonst. Wetter, Kalender aus dem Netz, Nachrichten, Home Assistant, Abgleich mit einem zweiten Rahmen, Fernzugriff und Updates gibt es so nicht. Auch Sicherheitsupdates bleiben aus, bis der Rahmen wieder in ein WLAN kommt.

Umstellen: Am Handy die Seite des Rahmens öffnen, unter „Gerät“ den Punkt „Ohne Internet nutzen“ öffnen, Namen und Passwort festlegen. Das Display zeigt danach einen neuen QR-Code. Verbinde dich darüber und melde dich mit dem Passwort des Rahmens an, erst dann gilt die Umstellung. Meldet sich zehn Minuten lang niemand an, stellt der Rahmen alles zurück.

Zurück ins WLAN: an derselben Stelle „Zurück ins WLAN“ wählen. Das alte WLAN kennt der Rahmen noch, ein neues wählst du aus der Liste. Klappt die Verbindung nicht, kommt der Hotspot wieder.

Der Hotspot muss nicht ständig senden. Du kannst ein tägliches Zeitfenster einstellen, etwa 17 bis 21 Uhr, oder ihn nur nach dem Einstecken senden lassen. Nach jedem Einstecken ist er in jedem Fall 30 Minuten an. Kommst du außerhalb der Zeit nicht auf den Rahmen, zieh den Stecker einmal und steck ihn wieder ein.

Die Uhr geht nach jedem Stromausfall verloren, denn der Rahmen hat keine Batterie dafür. Bis zur nächsten Anmeldung zeigt er weder Uhrzeit noch Datum; Fotos wechseln weiter, Einträge mit Tag oder Uhrzeit im Wochenplan warten, und die Ruhezeit gilt nicht. Sobald du dich mit dem Handy anmeldest, übernimmt er dessen Zeit. Ohne Internet geht die Uhr mit den Wochen etwas falsch. Jede Anmeldung stellt sie nach.

Manche Handys melden „kein Internet“ und wollen das WLAN wechseln: verbunden bleiben. Ob mobile Daten dabei weiterlaufen, hängt vom Handy ab. Auch die Reichweite ist von Wohnung zu Wohnung verschieden: Rechne mit demselben Raum und vielleicht dem nächsten.

## Passwort vergessen

Der Rahmen hat bis zu zwei Passwörter: eins für das WLAN, das er selbst sendet, und eins für die Anmeldung auf seiner Seite. Für beide gilt derselbe Weg, und du brauchst weder Computer noch WLAN dafür.

1. Stecker ziehen, wieder einstecken, 2 Minuten warten.
2. Noch einmal genauso. Läuft der Rahmen ohne Internet, fragt das Display jetzt „Passwort vergessen?“.
3. Ein drittes Mal einstecken und stecken lassen. Nach etwa 2 Minuten stehen WLAN-Name, WLAN-Passwort und ein sechsstelliger Code auf dem Display.

Auf die Sekunde kommt es nicht an, alles zwischen anderthalb und vier Minuten zählt. Fotos, Seiten und Einstellungen bleiben, wie sie sind.

Fehlte dir nur das WLAN-Passwort, bist du fertig: ablesen und verbinden. Weißt du auch das Passwort für die Anmeldung nicht mehr, tippe auf der Anmeldeseite auf „Passwort vergessen?“, gib den Code ein und lege ein neues fest. Alle anderen Handys müssen sich danach neu anmelden. Der Code gilt 15 Minuten und höchstens fünf Versuche. Zu spät? Dann noch einmal von vorn.

Läuft der Rahmen ohne Internet, kannst du unter „Gerät“, „WLAN und Hotspot“ eine Zugangskarte drucken, auf der das alles steht. Leg sie hinter den Rahmen.

### Das Display ist kaputt

Dann geht es über die Speicherkarte. Rahmen ausstecken, Karte in einen Computer stecken und im Laufwerk „bootfs“ eine leere Datei mit dem Namen `zuruecksetzen.txt` anlegen. Karte zurück in den Rahmen und 5 Minuten einstecken. Er vergisst nur das Passwort für die Anmeldung.

Lief er ohne Internet, steck die Karte danach noch einmal in den Computer: In der Datei `zugang.txt` stehen Name und Passwort seines WLANs. Verbinde dich damit, öffne `http://10.42.0.1` und lege ein neues Passwort fest.

## Wenn etwas anderes nicht klappt

- Strom weg beim ersten Start: einfach wieder einstecken, der Rahmen macht weiter.
- Das Display ist nach 15 Minuten noch leer: Netzteil prüfen (mindestens 1,2 A, das steht auf dem Netzteil) und die Karte neu beschreiben, am besten eine andere.
- Falsches WLAN-Passwort eingegeben: Nach kurzer Zeit sendet der Rahmen wieder sein eigenes WLAN, das Display nennt den Grund.
- Neuer Router oder Adresse vergessen: dreimal einstecken wie unter „Passwort vergessen“. Der Rahmen sendet dann 15 Minuten lang sein eigenes WLAN, darüber wählst du das neue aus.
- Dein WLAN fehlt in der Liste: Ältere Rahmen wie der mit dem Zero W kennen nur WLAN mit 2,4 GHz. Schalte es in den Einstellungen des Routers ein, meist steht es unter „Funknetz“.
