# Veröffentlichen

Alles läuft auf dem Mac. GitHub bekommt fertige, signierte Dateien und nie den privaten Schlüssel.

## Einmalig: Schlüssel anlegen

```
cd packaging/release
./release.sh schluessel neu haupt
./release.sh schluessel neu reserve
./release.sh schluessel zeigen haupt
./release.sh schluessel zeigen reserve
```

Die beiden `Rust:`-Zeilen kommen nach `PUBLIC_KEY` und `NEXT_KEY` in `crates/eink-device/src/update.rs`. Beim Lesen fragt der Schlüsselbund nach; dort „Erlauben“ wählen, nicht „Immer erlauben“.

Beide Schlüssel in den Passwortmanager übernehmen: Schlüsselbundverwaltung öffnen, nach `eink-update-schluessel` suchen, „Passwort einblenden“. Den Eintrag `reserve` danach im Schlüsselbund löschen, damit nicht beide zusammen gestohlen werden können. Gehen beide verloren, bekommt kein Rahmen mehr ein Update; er läuft weiter, braucht dann aber eine neu beschriebene Karte.

Das GitHub-Token ist ein „Fine-grained token“ nur für dieses Repo mit „Contents: Read and write“:

```
security add-generic-password -s eink-github-token -a github -T "" -w
```

## Eine Version

1. Version in `Cargo.toml` setzen, im `CHANGELOG.md` den Abschnitt `## [2.1.0] - JJJJ-MM-TT` schreiben, committen und zu GitHub bringen.
2. `EINK_DOPPELT=1 ./release.sh bauen 2.1.0` testet, baut für alle drei Ziele zweimal und vergleicht.
3. `./release.sh signieren 2.1.0 "Was ist neu, in einem Satz"`
4. `./hochladen.sh version 2.1.0 --ja`
   SD-Image: `../image/bau.py` und `../image/pruefen.py` (siehe dort), dann `./hochladen.sh image 2.1.0 <ordner> --ja`.
5. `./hochladen.sh kanal vorschau 2.1.0 --ja`: Rahmen im Kanal „Vorschau“ nehmen sie in der nächsten Nacht.
6. Ein paar Tage zusehen, dann `./hochladen.sh kanal stabil 2.1.0 --ja`. Die übrigen Rahmen folgen 3 bis 5 Tage, nachdem sie die Version zuerst gesehen haben.

Zurückziehen: `./hochladen.sh kanal stabil 2.0.9 --zurueckziehen --ja`, ebenso für `vorschau`. Wer die Version schon hat, behält sie, bis eine höhere erscheint.

## Schlüssel wechseln

Ein Rahmen nimmt Updates an, die mit einem der beiden eingebauten Schlüssel signiert sind.

1. Reserveschlüssel aus dem Passwortmanager zurück in den Schlüsselbund, einen neuen Schlüssel `neu` anlegen.
2. Im Quelltext `PUBLIC_KEY` = bisherige Reserve, `NEXT_KEY` = `neu`.
3. Diese Version mit `./release.sh signieren <version> "…" reserve` signieren. Alle Rahmen kennen die Reserve schon.
4. Ab der nächsten Version gilt der alte Hauptschlüssel nicht mehr. Rahmen, die diese eine Version nie bekommen haben, nehmen ihn weiter an.

## Regel für Datenformate

Eine Version darf ein neues Format erst schreiben, wenn die vorige es schon lesen kann. Der Startwächter stellt nach einem Rückfall zwar die Dateien von vor dem Update wieder her, dabei gehen aber Änderungen an genau diesen Dateien verloren.

## Vorher prüfen

`packaging/test/fehlertest.sh` (Updates mit Störungen aller Art) und `packaging/test/releasetest.sh` (Signieren und Hochladen gegen eine nachgebaute API) laufen ohne echten Schlüssel und ohne Internet.

## Auf dem Rahmen

- `eink update` sucht und legt eine neue Version bereit, ohne Neustart. Von selbst läuft das jede Nacht in der Ruhezeit.
- `EINK_OLD_PORT=0` (in `/etc/eink/env`) schaltet die Umleitung von der alten Adresse mit `:5000` ab.
