#!/bin/bash
# Läuft bei GitHub (veroeffentlichen.yml): macht aus einem Zweig ausgabe/…, den
# uebergeben.sh angelegt hat, eine Veröffentlichung. Prüft vorher die
# Unterschrift mit den öffentlichen Schlüsseln aus dem Hauptzweig.
#   ausgabe.sh <ordner des Zweigs>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
from=${1:?Ordner fehlt}
die() { echo "::error::$*" >&2; exit 1; }
read -r what channel v <"$from/AUFTRAG"
[[ $v =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || die "unbrauchbare Version"
[[ "$what $channel" =~ ^(version|kanal)\ (vorschau|stabil)$ ]] || die "unbekannter Auftrag"
EINK_DIST=$(mktemp -d)
export EINK_DIST
dist=$EINK_DIST/$v
if [ "$what" = version ]; then
    mkdir "$dist"
    cp "$from"/eink-*.tar.gz "$from"/update-*.json "$from/SHA256SUMS" "$dist/"
    "$here/release.sh" pruefen "$v" || die "Prüfung gescheitert"
    ! gh release view "eink-$v" >/dev/null 2>&1 || die "eink-$v gibt es schon"
    gh release create "eink-$v" --target main --title "E-Ink Display $v" --notes-file "$from/HINWEIS" \
        --prerelease --latest=false "$dist"/eink-*.tar.gz "$dist"/update-*.json "$dist/SHA256SUMS"
else
    # Archive aus der Veröffentlichung selbst: Der Kanal zeigt nie auf etwas anderes.
    mkdir "$dist"
    gh release download "eink-$v" --dir "$dist" --pattern 'eink-*.tar.gz' || die "eink-$v fehlt"
    cp "$from"/update-"$channel"-*.json "$dist/"
    (cd "$dist" && shasum -a 256 eink-*.tar.gz update-*.json >SHA256SUMS)
    "$here/release.sh" pruefen "$v" || die "Prüfung gescheitert"
    gh release view "kanal-$channel" >/dev/null 2>&1 ||
        gh release create "kanal-$channel" --target main --title "Updatekanal $channel" --prerelease --latest=false \
            --notes "Wird von den Bilderrahmen gelesen. Bitte nicht löschen."
    gh release upload "kanal-$channel" --clobber "$dist"/update-"$channel"-*.json
fi
rm -rf "${EINK_DIST:?}"
echo "fertig: $what $channel $v"
