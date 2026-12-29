# Paper Pictures: Rahmen bauen und weitergeben

[English](guide.md) · Deutsch

Diese Anleitung ist für dich, wenn du Rahmen baust und verschenkst. Programmieren musst du nicht. Hast du einen fertigen Rahmen bekommen, brauchst du nur die [Hilfe](help.de.md).

**Du willst Rahmen verkaufen? Bitte vorher absprechen und klären.** Die [Lizenz](../LICENSE) des Programms erlaubt nur nicht kommerzielle Nutzung. Für einen Verkauf brauchst du also erst unser Einverständnis, am einfachsten über ein [Issue](https://github.com/Kilian-Schwarz/eink-display/issues). Wer Elektrogeräte verkauft, hat außerdem eigene Pflichten. Welche das bei dir sind, können wir dir nicht sagen; frag eine Beratungsstelle.

- [Teile](#teile)
- [Speicherkarte beschreiben](#speicherkarte-beschreiben)
- [Zusammenstecken](#zusammenstecken)
- [Erster Test auf dem Tisch](#erster-test-auf-dem-tisch)
- [Einbau ins Gehäuse](#einbau-ins-gehäuse)
- [Einrichtung einmal testen](#einrichtung-einmal-testen)
- [Zurücksetzen und einpacken](#zurücksetzen-und-einpacken)
- [Wenn etwas nicht klappt](#wenn-etwas-nicht-klappt)
- [Ohne Internet betreiben](#ohne-internet-betreiben)
- [Prüfliste vor der Weitergabe](#prüfliste-vor-der-weitergabe)

## Teile

| Teil | Darauf achten |
|---|---|
| Raspberry Pi: Zero W, Zero 2 W oder 3B | Das ist der kleine Computer im Rahmen. Den Zero gibt es mit und ohne Stiftleiste. Nimm ihn mit, sonst musst du löten. |
| Display: Waveshare 7,5 Zoll V2 oder Waveshare 7,3 Zoll E | Das erste zeigt Schwarz, Weiß und Grau, das zweite sechs Farben. Kauf es mit der Steckplatine für den Raspberry Pi, auf der Packung „HAT“ genannt. |
| Speicherkarte (microSD) | Ab 4 GB, besser 16 oder 32 GB. |
| Netzteil für den Raspberry Pi | Mindestens 1,2 A. Die Zahl steht auf dem Netzteil. |
| Zum Beschreiben: Computer mit Kartenleser | Du brauchst ihn nur für die Speicherkarte. |

Andere Displays derselben Größe sehen oft gleich aus und funktionieren trotzdem nicht. Vergleiche vor dem Kauf die genaue Bezeichnung.

## Speicherkarte beschreiben

Lade die Datei `bilderrahmen-….img.xz` von den [Releases](https://github.com/Kilian-Schwarz/eink-display/releases). Liegt dort noch keine, gibt es noch keine fertige Ausgabe. Lass die Datei so, wie sie ist, und entpacke sie nicht. Dazu brauchst du das kostenlose Programm Raspberry Pi Imager von raspberrypi.com/software.

Alles, was bisher auf der Karte ist, wird gelöscht.

1. Steck die Karte in den Computer und öffne den Imager.
2. Wähle als Modell deinen Raspberry Pi, etwa „Raspberry Pi Zero“ für den Zero W.
3. Geh bei der Auswahl des Betriebssystems ganz nach unten. Klick auf „Eigenes Image“ (englisch „Use custom“) und wähle die Datei aus.
4. Wähle die Karte als Ziel. Schau dabei auf Name und Größe: Eine externe Festplatte in dieser Liste würde genauso gelöscht.
5. Fragt der Imager nach Anpassungen wie WLAN oder Benutzername, lehne ab. Der Rahmen beachtet sie nicht.
6. Starte das Schreiben und warte, bis auch die Überprüfung fertig ist. Will Windows danach das Laufwerk „formatieren“, brich immer ab.

Jeder Rahmen bekommt seine eigene, frisch beschriebene Karte. Kopiere keine Karte aus einem fertigen Rahmen: Mit ihr gibst du dein WLAN-Passwort und deine Fotos weiter.

## Zusammenstecken

Das Netzteil bleibt weg, bis alles steckt.

<img src="images/help/aufbau.svg" width="640" alt="Reihenfolge der Teile: Display, orangenes Kabel, Adapter, weißes Kabel, Steckplatine auf dem Raspberry Pi mit Speicherkarte, Netzteil">

1 Display, 2 orangenes Kabel, 3 Adapter, 4 weißes Kabel, 5 Steckplatine auf dem Raspberry Pi, 6 Speicherkarte, 7 Netzteil

1. Schieb die Speicherkarte in den Raspberry Pi.
2. Steck die Steckplatine des Displays auf die Stiftleiste. Alle Stifte müssen sitzen, keine Reihe darf überstehen.
3. Hat die Platine kleine Schalter, stell sie nach dem Beiblatt des Displays ein.
4. Verbinde Display, Adapter und Steckplatine mit den flachen Kabeln.

**Beim weißen Kabel geht am häufigsten etwas schief.** Es passt in beide Richtungen, funktioniert aber nur in einer.

<img src="images/help/kabel.svg" width="420" alt="Links falsch: Am Stecker ist ein blauer Streifen zu sehen. Rechts richtig: Zu sehen sind Schrift und silberne Streifen">

Sieh dir beide Enden an. Auf der Seite mit den Steckern müssen Schrift und silberne Streifen zu sehen sein. Siehst du dort einen blauen Streifen, ist dieses Ende verkehrt. So drehst du es um:

1. Klapp den schwarzen Riegel hoch.
2. Zieh das Kabel gerade heraus und dreh es um.
3. Schieb es bis zum Anschlag hinein und drück den Riegel wieder zu.

Das orangene Kabel lässt du stecken. Die Farben hier gelten für das Display mit 7,3 Zoll. Bei anderen kann das Kabel anders aussehen.

## Erster Test auf dem Tisch

Teste, bevor du etwas festschraubst oder klebst.

1. Steck das Netzteil ein. Beim ersten Mal dauert es einige Minuten.
2. Das Display flackert. Danach zeigt es „Rahmen mit dem WLAN verbinden“ und einen QR-Code.
3. Zieh den Stecker wieder. Der QR-Code bleibt stehen, denn das Display hält sein Bild ohne Strom.

Ist nach 15 Minuten nichts zu sehen, lies weiter bei [Wenn etwas nicht klappt](#wenn-etwas-nicht-klappt).

## Einbau ins Gehäuse

Der Rahmen zeigt seine Bilder im Querformat. Steht das Bild nach dem Einbau auf dem Kopf, schalte unter „Gerät“ den Punkt „Bild steht auf dem Kopf“ ein. Das bleibt auch nach dem Zurücksetzen so.

- **Kein Druck auf das Display.** Es liegt nur auf und wird am Rand gehalten.
- **Keine Nässe.** Lass Leim, Öl und Lack ganz trocknen, bevor du das Display einsetzt.
- **Flache Kabel nicht knicken.** Leg sie in einem weiten Bogen.
- **Stecker erreichbar lassen.** Wer sein Passwort vergisst, zieht dreimal den Stecker. Das muss ohne Werkzeug gehen.
- **An die Speicherkarte kommen.** Plane eine Rückwand, die du abschrauben kannst.
- **Kein Metall um den Raspberry Pi.** Es schirmt das WLAN ab.

Ausgelegt ist das Display für 0 bis 50 °C. Pralle Sonne schadet ihm.

Steck den Rahmen nach dem Einbau noch einmal ein. Beim Zuschrauben verrutscht leicht ein Kabel.

## Einrichtung einmal testen

Geh den Weg so, wie ihn die beschenkte Person geht, am besten mit dem [Beipackzettel](print/beipackzettel-a4.pdf) in der Hand. Nimm dafür dein eigenes WLAN und irgendein Passwort. Beides löschst du danach wieder.

1. Folge den drei Schritten auf dem Zettel, bis „Verbunden“ auf dem Display steht.
2. Verbinde dein Handy wieder mit deinem WLAN, scanne den neuen Code und lade ein Foto hoch.
3. Öffne das Foto und tippe auf „Jetzt anzeigen“. Sitzt es auf dem Display gerade, und ist nichts abgeschnitten?

## Zurücksetzen und einpacken

Setz den Rahmen immer zurück, bevor du ihn weggibst. Sonst stehen dein WLAN-Passwort und deine Fotos noch darauf.

1. Öffne die Seite des Rahmens und tippe unten auf „Gerät“.
2. Tippe auf „Zurücksetzen“ und dann auf „Rahmen zurücksetzen“.
3. Nimm den Haken bei „Meine Fotos behalten“ heraus.
4. Setz den Haken darunter und tippe auf „Jetzt zurücksetzen“.
5. Lass den Stecker drin, bis das Display wieder den QR-Code zum Einrichten zeigt. Warte dann noch 5 Minuten und zieh ihn.

Der QR-Code bleibt im Karton auf dem Display stehen. Das ist in Ordnung. Er funktioniert aber erst, wenn der Rahmen wieder Strom hat.

Druck den Zettel [auf Deutsch](print/beipackzettel-a4.pdf) oder [auf Englisch](print/leaflet-a4.pdf): beidseitig, über die kurze Kante wenden, Größe 100 %. Ein Blatt ergibt zwei Zettel. Trag auf der Rückseite deinen Namen und deine Telefonnummer ein. Die Hilfe schickt die Leute mit allem, was Kabel und Speicherkarte betrifft, zu dir.

Leg das Netzteil dazu, mit dem du getestet hast. Mit einem schwächeren bleibt das Display womöglich leer.

## Wenn etwas nicht klappt

### Das Display bleibt leer

Geh der Reihe nach vor und zieh vor jedem Griff ins Gehäuse den Stecker.

1. Sieh dir das weiße Kabel an, und zwar [beide Enden](#zusammenstecken). Kaputt geht vom falschen Einstecken meist nichts.
2. Prüfe das Netzteil. Es braucht mindestens 1,2 A.
3. Beschreib die Karte neu, am besten eine andere.

Nach dem Einstecken sollte das Display innerhalb von 5 Minuten flackern.

War beim ersten Start der Strom weg, steck den Rahmen einfach wieder ein. Er macht weiter.

### Er findet das WLAN nicht

- **Es fehlt in der Liste:** Ältere Rahmen wie der mit dem Zero W kennen nur WLAN mit 2,4 GHz. Das schaltest du am Router ein, meist unter „Funknetz“.
- **Das Passwort war falsch:** Nach kurzer Zeit sendet der Rahmen wieder sein eigenes WLAN. Den Grund nennt das Display.
- **Der Router erlaubt nur WPA3:** Stell ihn auf „WPA2 + WPA3“ um. WPA3 allein kann der Rahmen nicht.

### Das Display ist kaputt und das Passwort weg

Sonst reicht für ein neues Passwort [dreimal Stecker ziehen](help.de.md#passwort-vergessen). Bleibt das Display dabei dunkel, geht es über die Speicherkarte:

1. Zieh den Stecker, nimm die Karte heraus und steck sie in einen Computer.
2. Leg im Laufwerk „bootfs“ eine leere Datei mit dem Namen `zuruecksetzen.txt` an.
3. Steck die Karte zurück und lass den Rahmen 5 Minuten am Strom. Er vergisst nur das Passwort für die Anmeldung.

Lief er ohne Internet, steck die Karte danach noch einmal in den Computer. In der Datei `zugang.txt` stehen Name und Passwort seines WLANs. Verbinde dich damit, öffne `http://10.42.0.1` und leg ein neues Passwort fest.

## Ohne Internet betreiben

Dieser Betrieb ist am echten Rahmen noch nicht getestet. Rechne damit, dass etwas hakt.

In einer Gartenlaube oder bei Leuten ohne Internet sendet der Rahmen dauerhaft sein eigenes kleines WLAN, den Hotspot. Fotos, Seiten und Wochenplan funktionieren wie sonst. Wetter, Kalender aus dem Netz, Nachrichten, Home Assistant, Abgleich mit einem zweiten Rahmen, Fernzugriff und Updates gibt es so nicht. Auch Sicherheitsupdates bleiben aus, bis der Rahmen wieder in ein WLAN kommt.

**Gleich beim Einrichten:** Tippe unter der Liste mit den WLANs auf „Ohne WLAN nutzen“.

**Später umstellen:** Öffne am Handy die Seite des Rahmens, tippe auf „Gerät“ und dann auf „Ohne Internet nutzen“. Leg Namen und Passwort fest. Das Display zeigt danach zwei QR-Codes. Scanne erst den bei 1, dann den bei 2, und melde dich mit dem Passwort des Rahmens an, erst dann gilt die Umstellung. Meldet sich zehn Minuten lang niemand an, stellt der Rahmen alles zurück.

**Zurück ins WLAN:** Wähle an derselben Stelle „Zurück ins WLAN“. Das alte WLAN kennt der Rahmen noch, ein neues wählst du aus der Liste. Klappt die Verbindung nicht, kommt der Hotspot wieder.

**Sendezeiten:** Du kannst ein tägliches Zeitfenster einstellen, etwa 17 bis 21 Uhr, oder den Hotspot nur nach dem Einstecken senden lassen. Nach jedem Einstecken ist er in jedem Fall 30 Minuten an. Außerhalb der Zeit hilft es, den Stecker einmal zu ziehen und wieder einzustecken.

**Uhrzeit:** Nach einem Stromausfall kennt der Rahmen die Uhrzeit nicht mehr. Bis zur nächsten Anmeldung zeigt er weder Uhrzeit noch Datum. Fotos wechseln weiter, Einträge mit Tag oder Uhrzeit im Wochenplan warten, und die Ruhezeit gilt nicht. Meldest du dich mit dem Handy an, übernimmt er dessen Zeit.

**Passwörter:** So ein Rahmen hat zwei, eins für seinen Hotspot und eins für die Anmeldung. Für beide hilft [dreimal Stecker ziehen](help.de.md#passwort-vergessen). Unter „Gerät“, „WLAN und Hotspot“ kannst du eine Zugangskarte drucken. Leg sie hinter den Rahmen.

Melden Handys „kein Internet“, bleib verbunden. Rechne beim Empfang mit demselben Raum und vielleicht dem nächsten.

## Prüfliste vor der Weitergabe

- [ ] Das Bild erscheint, gerade und richtig herum.
- [ ] Die Einrichtung habe ich einmal ganz getestet, bis zum ersten Foto.
- [ ] Der Rahmen ist zurückgesetzt, auch meine Fotos sind weg.
- [ ] Das Display zeigt wieder den QR-Code für die Einrichtung.
- [ ] Das getestete Netzteil liegt dabei, mindestens 1,2 A.
- [ ] Der Zettel liegt dabei, mit meinem Namen und meiner Telefonnummer.
- [ ] Nur beim Verkauf: Erlaubnis und Pflichten sind geklärt.

<!-- nur-github -->
Diese Anleitung gibt es auch [zum Ausdrucken](print/bauanleitung-a4.pdf).
<!-- /nur-github -->
