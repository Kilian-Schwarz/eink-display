# Paper Pictures

[English](README.md) · Deutsch

Fotos, Kalender und Wetter auf einem Display, das wie bedrucktes Papier aussieht und nur beim Bildwechsel nennenswert Strom braucht. Gesteuert wird der Rahmen vom Handy aus, im eigenen WLAN und ohne Konto. Wo es kein Internet gibt, soll er sein eigenes WLAN aufmachen.

![Sechs Beispielseiten: Wetter, Foto mit Datum, Müllabfuhr, Uhr, Geburtstag, Essensplan](docs/images/examples.png)

**Es gibt noch keine fertige Version zum Herunterladen.** Das SD-Karten-Image wurde einmal komplett auf einem Raspberry Pi 3 mit dem Farbdisplay (7,3 Zoll) eingerichtet, vom Beschreiben der Karte bis ins WLAN. Vor der ersten Ausgabe sind weitere Tests nötig, danach liegt es unter [Releases](https://github.com/Kilian-Schwarz/eink-display/releases). Die Oberfläche gibt es auf Deutsch und Englisch.

## Was du brauchst

| Teil | Unterstützt |
|---|---|
| Raspberry Pi | Zero W, Zero 2 W, 3B |
| Display | Waveshare 7,5 Zoll V2 (Schwarz-Weiß, 4 Graustufen) oder Waveshare 7,3 Zoll E (6 Farben) |
| Dazu | SD-Karte ab 4 GB, Netzteil ab 1,2 A |

Andere Displays derselben Größe sehen oft gleich aus und funktionieren trotzdem nicht. Schau vor dem Kauf auf die genaue Bezeichnung.

## Einrichten

1. Image aus den Releases mit dem Raspberry Pi Imager auf die SD-Karte schreiben.
2. Karte in den Pi, Netzteil anschließen, ein paar Minuten warten. Das Display zeigt einen QR-Code.
3. Code mit dem Handy scannen. Er verbindet dich mit dem WLAN des Rahmens, es heißt `Paper-Pictures-` und vier Zeichen. Eine Seite geht auf: eigenes WLAN antippen, dessen Passwort eingeben, dann ein Passwort für den Rahmen festlegen.
4. Handy zurück ins eigene WLAN, den neuen Code vom Display scannen, Fotos hochladen.

Für alle, die einen fertigen Rahmen haben, gibt es die [Hilfe](docs/help.de.md) mit Bildern, auch für Umzug und vergessenes Passwort.

Du baust selbst, für dich oder zum Verschenken? In der [Bauanleitung](docs/guide.de.md) stehen Teile, Speicherkarte, Kabel, Einbau und eine Prüfliste, auch [zum Ausdrucken](docs/print/bauanleitung-a4.pdf). Leg jedem Rahmen den [Beipackzettel](docs/print/beipackzettel-a4.pdf) bei. Ein beidseitig bedrucktes A4-Blatt ergibt zwei Stück.

## Was er sonst noch kann

**Ohne Internet.** In der Gartenlaube oder bei Leuten ohne Internet sendet der Rahmen seinen eigenen Hotspot, und du verbindest das Handy direkt damit. Wetter, Nachrichten und Updates fehlen dann. Am echten Rahmen ist dieser Betrieb noch nicht getestet. [Mehr in der Anleitung](docs/guide.de.md#ohne-internet-betreiben).

**Uhr.** Auf dem Schwarz-Weiß-Display kann sie jede Minute weiterspringen, auf Wunsch auch mit Sekunden. Sekunden nutzen das Display stark ab; der Rahmen warnt dich vor dem Einschalten. [Was das bedeutet](docs/clock-and-photos.de.md).

**Wetter, Kalender und Uhr einzeln.** Ändert sich nur das Wetter, zeichnet das Schwarz-Weiß-Display auch nur diese Stelle neu, ohne dass die ganze Seite flackert. Liegt das Wetter auf einem Foto oder auf Grau, wartet die Änderung auf den nächsten vollen Bildwechsel. Das Farbdisplay kann das nicht, dort wechselt immer das ganze Bild. Am echten Rahmen haben wir das bisher nur mit der Uhr gesehen, mit Wetter und Kalender noch nicht.

**Fotos.** Dunkle Bilder hellt der Rahmen von selbst auf, abgestimmt auf das Display. Reicht das nicht, gibt es einen Regler. Jedes Foto bekommt auf Wunsch einen Titel zum Wiederfinden und einen Text, der unten links im Bild steht.

**Geburtstage und Jahrestage.** Du pflegst eine Liste auf dem Rahmen, und eine Seite zeigt, wer als Nächstes dran ist.

**Mehrere Kalender.** Ein Kalenderfeld fasst bis zu fünf Kalender zusammen. Jeder Termin trägt ein Kürzel, damit du siehst, woher er kommt. Fällt ein Kalender aus, bleiben die anderen stehen.

**Müllabfuhr.** Der Rahmen zeigt, welche Tonne als Nächstes abgeholt wird, als Hinweis oder als Liste. Die Termine kommen aus einer Kalenderadresse oder aus einer Kalenderdatei deines Entsorgers. Mit der echten Datei eines Entsorgers ist das noch nicht geprüft.

**Geräteübersicht.** Unter „Gerät“ stehen alle Einstellungen in vier Gruppen, viele mit ihrem aktuellen Stand. Was Probleme macht, steht oben.

**Zwei Rahmen.** Sie können Fotos und Seiten gemeinsam nutzen. Verbinden lässt sich ein Rahmen erst, wenn du es an ihm unter „Gerät“ erlaubst, und die Erlaubnis läuft nach einigen Minuten ab.

**Von unterwegs.** Ein VPN (NetBird, Tailscale oder WireGuard) lässt sich in der Oberfläche einrichten. Daneben gibt es unter „Gerät“ den Punkt „Von unterwegs“, der ohne VPN auskommt: Der Rahmen hält eine Leitung zu einem Server, und über den bedienst du ihn. Ab Werk ist das aus. Der Server ist ein eigenes Projekt und nicht öffentlich; der voreingestellte läuft im Probebetrieb, einen Zugang für alle gibt es nicht. Wer ihn betreibt, könnte technisch mitlesen, was du unterwegs ansiehst. Darauf weist der Rahmen vor dem Einschalten hin.

## Welche Daten den Rahmen verlassen

Fotos und Einstellungen liegen auf der SD-Karte im Rahmen. Ins Internet geht er für das, was du einschaltest: Wetter, Kalender, Nachrichten. Der jeweilige Anbieter sieht dabei deine Internetadresse, beim Wetter auch den Ort. Nachts fragt der Rahmen beim Updatedienst nach einer neuen Version. Einmal am Tag meldet er dort außerdem seine Version, den Displaytyp und das Pi-Modell, ob Updates geklappt haben und wo das Programm abgestürzt ist. Fotos, Texte, Namen, Ort und WLAN sind nie dabei. Das ist ab Werk an. Ausschalten kannst du es bei der Einrichtung, auf der Startseite oder später unter „Gerät“, „Updates“. Wer das Programm ohne Updatedienst selbst baut, dessen Rahmen fragt und meldet nichts. Mit „Von unterwegs“ kann der Rahmen dem Server zusätzlich einmal am Tag melden, wie oft sich das Bild geändert hat, wie lange er lief und wie oft er gestartet ist, dazu das Modell des Displays und eine Prüfsumme der Gerätenummer. Das lässt sich dort abschalten. Die Verbindung zwischen Handy und Rahmen ist im eigenen WLAN nicht verschlüsselt; stell ihn deshalb nicht offen ins Internet.

## Lizenz

Der Quelltext ist einsehbar. Privat darfst du das Programm benutzen, ansehen und anpassen. Verkaufen oder geschäftlich nutzen geht nur nach Absprache, am einfachsten über ein [Issue](https://github.com/Kilian-Schwarz/eink-display/issues). Es gilt der Text der [PolyForm Noncommercial License 1.0.0](LICENSE). Fremde Teile stehen in [NOTICE](NOTICE), das Betriebssystem im SD-Image hat [eigene Lizenzen](docs/sd-image-licenses.de.md).

„E Ink“ ist eine Marke der E Ink Corporation. Dieses Projekt hat keine Verbindung zu ihr, auch nicht zu Waveshare oder Raspberry Pi.

## Für Entwickler

Bauen und Aufbau: [docs/technical.de.md](docs/technical.de.md). Mitmachen: [CONTRIBUTING.md](CONTRIBUTING.md). Sicherheitslücke gefunden: [SECURITY.md](SECURITY.md).
