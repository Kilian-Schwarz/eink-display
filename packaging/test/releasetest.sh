#!/bin/bash
# Prüft Signieren und Hochladen ohne echten Schlüssel und ohne GitHub: eigener
# Schlüsselbund in einem Wegwerfordner, nachgebaute API auf diesem Rechner.
# Nur macOS. Dauert wenige Sekunden.
set -uo pipefail
here=$(cd "$(dirname "$0")" && pwd)
rel=$here/../release
W=$(mktemp -d "${TMPDIR:-/tmp}/eink-rel.XXXXXX")
fails=0
server=
listed=$(security list-keychains)
cleanup() {
    [ -z "$server" ] || kill "$server" 2>/dev/null
    security delete-keychain "$W/test.keychain-db" 2>/dev/null
    rm -rf "${W:?}"
}
trap cleanup EXIT
check() { if eval "$2"; then echo "  ok     $1"; else echo "  FEHLER $1"; fails=$((fails + 1)); fi; }

export EINK_KEYCHAIN=$W/test.keychain-db EINK_DIST=$W/dist EINK_KEYS_FILE=$W/update.rs EINK_TEST_TOKEN=testtoken
security create-keychain -p test "$EINK_KEYCHAIN"
security unlock-keychain -p test "$EINK_KEYCHAIN"
check "Suchliste der Schlüsselbunde unverändert" '[ "$(security list-keychains)" = "$listed" ]'

for k in haupt reserve fremd; do "$rel/release.sh" schluessel neu $k >"$W/neu.$k" 2>&1; done
check "Schlüssel wird nicht ersetzt" '! "$rel/release.sh" schluessel neu haupt 2>/dev/null'
secret=$(security find-generic-password -w -s eink-update-schluessel -a haupt "$EINK_KEYCHAIN")
check "Schlüssel liegt im Schlüsselbund" '[ ${#secret} = 64 ]'
rust() { "$rel/release.sh" schluessel zeigen "$1" | sed -n 's/^Rust: //p'; }
{
    echo "pub const PUBLIC_KEY: Option<[u8; 32]> = $(rust haupt);"
    echo "pub const NEXT_KEY: Option<[u8; 32]> ="
    echo "    $(rust reserve);"
} >"$EINK_KEYS_FILE"

fake() { # <version>
    mkdir -p "$EINK_DIST/$1"
    for z in armv6 aarch64 x86_64; do
        echo "Programm $1 $z" >"$W/eink"
        python3 "$rel/pack.py" "$W/eink" "$EINK_DIST/$1/eink-$z.tar.gz"
    done
}
export EINK_CHANGELOG=$W/CHANGELOG.md
printf '## [2.1.0] - 2027-01-01\n\n- Test\n\n## [2.1.1]\n\n- Test\n' >"$EINK_CHANGELOG"
check "ohne Abschnitt im CHANGELOG: abgelehnt" '! python3 "$rel/changelog.py" 9.9.9 2>/dev/null && [ "$(python3 "$rel/changelog.py" 2.1.0)" = "- Test" ]'
fake 2.1.0
python3 "$rel/pack.py" "$W/eink" "$W/zweimal.tar.gz"
check "Archiv ist wiederholbar" 'cmp "$W/zweimal.tar.gz" "$EINK_DIST/2.1.0/eink-x86_64.tar.gz"'
check "Signieren" '"$rel/release.sh" signieren 2.1.0 "Neue „Vorlagen“" >"$W/log" 2>&1'
fake 2.1.1
check "Signieren mit dem Reserveschlüssel" '"$rel/release.sh" signieren 2.1.1 Wechsel reserve >>"$W/log" 2>&1'
fake 2.1.2
check "Schlüssel, den kein Rahmen kennt: abgelehnt" '! "$rel/release.sh" signieren 2.1.2 x fremd >>"$W/log" 2>&1'
check "Privater Schlüssel in keiner Datei und Ausgabe" '! grep -rqF -e "$secret" "$W" --exclude="*.keychain-db*"'
cp -R "$EINK_DIST/2.1.1" "$W/heil"
echo x >>"$EINK_DIST/2.1.1/eink-armv6.tar.gz"
check "verändertes Archiv fällt auf" '! "$rel/release.sh" pruefen 2.1.1 >>"$W/log" 2>&1'
rm -rf "${EINK_DIST:?}/2.1.1"
mv "$W/heil" "$EINK_DIST/2.1.1"

python3 "$here/github.py" "$W" &
server=$!
disown "$server"
until [ -s "$W/PORT" ]; do sleep 0.1; done
EINK_API=http://127.0.0.1:$(cat "$W/PORT")
export EINK_API EINK_UPLOADS=$EINK_API EINK_WEB=$EINK_API
up() { "$rel/hochladen.sh" "$@" >>"$W/log" 2>&1; }
served() { curl -sf "$EINK_API/x/y/releases/download/kanal-$1/update-armv6.json" | python3 -c 'import json,sys; print(json.load(sys.stdin)["version"])' 2>/dev/null; }
check "ohne --ja geschieht nichts" 'up version 2.1.0 && ! curl -sf "$EINK_API/x/y/releases/download/eink-2.1.0/eink-armv6.tar.gz" >/dev/null'
check "Kanal vor dem Archiv: abgelehnt" '! up kanal vorschau 2.1.0 --ja'
check "Version hochladen" 'up version 2.1.0 --ja && up version 2.1.1 --ja'
check "dieselbe Version zweimal: abgelehnt" '! up version 2.1.0 --ja'
check "stabil ohne Vorschau: abgelehnt" '! up kanal stabil 2.1.0 --ja'
check "Vorschau" 'up kanal vorschau 2.1.0 --ja && [ "$(served vorschau)" = 2.1.0 ]'
check "stabil" 'up kanal stabil 2.1.0 --ja && [ "$(served stabil)" = 2.1.0 ]'
check "nächste Version" 'up kanal vorschau 2.1.1 --ja && up kanal stabil 2.1.1 --ja && [ "$(served stabil)" = 2.1.1 ]'
check "Zurückziehen" 'up kanal stabil 2.1.0 --zurueckziehen --ja && [ "$(served stabil)" = 2.1.0 ]'
[ "$fails" = 0 ] || tail -20 "$W/log"
echo "== $fails Fehler"
[ "$fails" = 0 ]
