# Mitmachen

Einen Fehler melden oder etwas wünschen: über die Vorlagen unter „Issues“. Bitte keine Fotos von Personen, WLAN-Namen oder Kalenderadressen anhängen, alles dort ist öffentlich.

Vor größerem Code erst ein Issue, sonst baust du womöglich etwas, das nicht hineinpasst.

## Rechte an Beiträgen

Mit einem Pull Request erklärst du:

- Der Beitrag ist von dir, oder du darfst ihn weitergeben. Fremdes nennst du mit Herkunft und Lizenz. Code unter GPL können wir nicht aufnehmen.
- Kilian Schwarz darf deinen Beitrag zeitlich und räumlich unbeschränkt nutzen, ändern und weitergeben, unter der Lizenz dieses Projekts und unter anderen Lizenzen, auch geschäftlichen. Das Urheberrecht behältst du.

Ohne den Haken dafür im Pull Request wird nichts übernommen.

## Vor dem Pull Request

`cargo clippy --locked --workspace --all-targets -- -D warnings -A clippy::result_large_err -A clippy::type_complexity` und `cargo test --locked --workspace` müssen durchlaufen. Neue Pakete: danach `python3 packaging/lizenzen.py`. Texte der Oberfläche sind deutsch.
