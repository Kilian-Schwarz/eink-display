# Veröffentlichen

Gebaut wird mit `release.sh`, signiert, hochgeladen und angehalten wird mit dem Befehl `mysvc` der Zentrale (`release.toml` an der Wurzel des Repos). Freigegeben wird in der Verwaltung.

## Konfiguration

Adressen und öffentliche Schlüssel stehen nicht im Quelltext. Der Bau setzt sie aus der Datei ein, die `EINK_UPDATE_CONFIG` nennt (Vorlage `update.conf.example`). Ohne sie sucht der Rahmen nie nach Updates.

- Auf dem Rahmen liegt die Adressliste änderbar in `/opt/eink/addresses.json`. Ein signiertes Adressdokument mit höherer Nummer ersetzt sie; die alte Adresse bleibt Rückfall, bis die neue einmal geantwortet hat. Die eingebauten Adressen sind immer der letzte Rückfall.
- Die Grundversion (`/usr/lib/eink/eink`, gestartet von `eink-rescue`) liest dieselbe Datei.
- Schlüssel ändern sich nur mit einem signierten Update. Die der Grundversion nie: Beide müssen vor dem ersten SD-Image endgültig sein.

## Eine Version

1. Version in `VERSION` setzen, im `CHANGELOG.md` den Abschnitt `## [2.1.0] - JJJJ-MM-TT` schreiben, committen und zu GitHub bringen. Das ist die einzige Stelle: `release.sh`, `package.sh` und der Image-Bau geben sie als `EINK_VERSION` an den Bau. Ein Bau ohne diese Angabe meldet die Nummer aus `Cargo.toml` (`2.0.0-dev`) und gilt als älter als jede Ausgabe.
2. `EINK_UPDATE_CONFIG=/pfad/update.conf EINK_DOPPELT=1 ./release.sh bauen 2.1.0` testet, baut für alle drei Ziele zweimal und vergleicht.
3. `mysvc release eink 2.1.0` signiert und lädt hoch, Freigabe im Browser.

## Schlüssel wechseln

Ein Rahmen nimmt Updates an, die mit einem seiner beiden Schlüssel signiert sind. Für einen Wechsel steht in der Konfiguration die bisherige Reserve als erster und ein neuer Schlüssel als zweiter Eintrag; diese Version wird mit der bisherigen Reserve signiert. Spätere Releases tragen `min_number` mindestens dieser Version.

## Regel für Datenformate

Eine Version darf ein neues Format erst schreiben, wenn die vorige es schon lesen kann. Der Startwächter stellt nach einem Rückfall zwar die Dateien von vor dem Update wieder her, dabei gehen aber Änderungen an genau diesen Dateien verloren.

## Vorher prüfen

`packaging/test/durchlauf.py` (zwei echte Programme, Update von A nach B samt Rückfall, nur Mac), `packaging/test/fehlertest.sh` (Updates mit Störungen aller Art) und `packaging/test/update-chain.sh` (Kette gegen lokale oder echte Adressen) laufen ohne echten Schlüssel.

## Auf dem Rahmen

- `eink update` sucht und legt eine neue Version bereit, ohne Neustart. Von selbst läuft das jede Nacht in der Ruhezeit.
- `EINK_OLD_PORT=0` (in `/etc/eink/env`) schaltet die Umleitung von der alten Adresse mit `:5000` ab.
