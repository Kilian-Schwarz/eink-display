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
check "Signieren" '"$rel/release.sh" signieren 2.1.0 vorschau "Neue „Vorlagen“" >"$W/log" 2>&1'
fake 2.1.1
check "Signieren mit dem Reserveschlüssel" '"$rel/release.sh" signieren 2.1.1 vorschau Wechsel reserve >>"$W/log" 2>&1'
fake 2.1.2
check "Schlüssel, den kein Rahmen kennt: abgelehnt" '! "$rel/release.sh" signieren 2.1.2 vorschau x fremd >>"$W/log" 2>&1'
check "Privater Schlüssel in keiner Datei und Ausgabe" '! grep -rqF -e "$secret" "$W" --exclude="*.keychain-db*"'
fake 2.2.0-rc.1
check "Vorabversion nie für stabil" '! "$rel/release.sh" signieren 2.2.0-rc.1 stabil x >>"$W/log" 2>&1 && "$rel/release.sh" signieren 2.2.0-rc.1 vorschau x >>"$W/log" 2>&1'
cp -R "$EINK_DIST/2.1.0" "$W/echt"
sed -i.alt 's/Neue/Alte/' "$EINK_DIST/2.1.0/update-vorschau-armv6.json" && rm "$EINK_DIST/2.1.0/"*.alt
(cd "$EINK_DIST/2.1.0" && shasum -a 256 eink-*.tar.gz update-*.json >SHA256SUMS)
check "geänderter Hinweistext fällt auf" '! "$rel/release.sh" pruefen 2.1.0 >>"$W/log" 2>&1'
rm -rf "${EINK_DIST:?}/2.1.0" && mv "$W/echt" "$EINK_DIST/2.1.0"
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
served() { curl -sf "$EINK_API/x/y/releases/download/kanal-$1/update-$1-armv6.json" | python3 -c 'import json,sys; print(json.load(sys.stdin)["version"])' 2>/dev/null; }
check "ohne --ja geschieht nichts" 'up version 2.1.0 && ! curl -sf "$EINK_API/x/y/releases/download/eink-2.1.0/eink-armv6.tar.gz" >/dev/null'
check "Kanal vor dem Archiv: abgelehnt" '! up kanal vorschau 2.1.0 --ja'
check "Version hochladen" 'up version 2.1.0 --ja && up version 2.1.1 --ja'
check "dieselbe Version zweimal: abgelehnt" '! up version 2.1.0 --ja'
check "stabil ohne Vorschau: abgelehnt" '! up kanal stabil 2.1.0 --ja'
check "Vorschau" 'up kanal vorschau 2.1.0 --ja && [ "$(served vorschau)" = 2.1.0 ]'
check "nur für Vorschau signiert: nicht nach stabil" '! up kanal stabil 2.1.0 --ja'
for v in 2.1.0 2.1.1; do "$rel/release.sh" signieren $v stabil "Neu für alle" >>"$W/log" 2>&1; done
check "stabil" 'up kanal stabil 2.1.0 --ja && [ "$(served stabil)" = 2.1.0 ]'
check "nächste Version" 'up kanal vorschau 2.1.1 --ja && up kanal stabil 2.1.1 --ja && [ "$(served stabil)" = 2.1.1 ]'
check "Zurückziehen" 'up kanal stabil 2.1.0 --zurueckziehen --ja && [ "$(served stabil)" = 2.1.0 ]'

# --- ohne Token: git-Zweig, danach die GitHub-Seite mit nachgebautem gh ---
git init -q --bare "$W/fern.git"
mkdir "$W/bin" "$W/gh"
cat >"$W/bin/gh" <<'GH'
#!/bin/bash
# gh release view|create|upload|download, Ordner statt GitHub.
S=$GH_FAKE tag=$3 what=$2; shift 3
case $what in
view) [ -d "$S/$tag" ] ;;
download) [ -d "$S/$tag" ] && cp "$S/$tag"/eink-*.tar.gz "$2/" ;;
create | upload)
    [ "$what" = upload ] || { echo "$*" | grep -q -- '--prerelease --latest=false' && mkdir "$S/$tag"; } || exit 1
    while [ $# -gt 0 ]; do
        case $1 in --clobber | --prerelease | --latest=false) ;; --*) shift ;; *) cp "$1" "$S/$tag/" ;; esac
        shift
    done ;;
esac
GH
chmod 755 "$W/bin/gh"
export EINK_REMOTE=$W/fern.git GH_FAKE=$W/gh
hand() { "$rel/uebergeben.sh" "$@" >>"$W/log" 2>&1; }
action() { # <zweig>: was bei GitHub liefe
    rm -rf "${W:?}/zweig" && git clone -q -b "$1" "$W/fern.git" "$W/zweig" 2>>"$W/log" &&
        env -u EINK_DIST PATH="$W/bin:$PATH" "$rel/ausgabe.sh" "$W/zweig" >>"$W/log" 2>&1
}
V=2.2.0-rc.1
check "Übergabe: ohne --ja kein Zweig" 'hand version $V && [ -z "$(git -C "$W/fern.git" branch)" ]'
check "Übergabe: Version" 'hand version $V --ja && action ausgabe/version-vorschau-$V && cmp "$W/gh/eink-$V/eink-armv6.tar.gz" "$EINK_DIST/$V/eink-armv6.tar.gz"'
check "Übergabe: zweimal abgelehnt" '! action ausgabe/version-vorschau-$V'
check "Übergabe: Kanal vor dem Archiv abgelehnt" '! hand kanal vorschau $V --ja'
[ -z "${EINK_CHANGELOG:-}" ] || printf '\n## [%s]\n\n- Test\n' $V >>"$EINK_CHANGELOG"
up version $V --ja
check "Übergabe: Kanal" 'hand kanal vorschau $V --ja && action ausgabe/kanal-vorschau-$V && cmp "$W/gh/kanal-vorschau/update-vorschau-armv6.json" "$EINK_DIST/$V/update-vorschau-armv6.json"'
check "Übergabe: Vorabversion nie nach stabil" '! hand kanal stabil $V --ja && [ ! -d "$W/gh/kanal-stabil" ]'
check "Übergabe: nichts vom Rechner im Zweig" '! grep -rqF --exclude-dir=.git -e "$HOME" -e "$(whoami)" "$W/zweig" && ! git -C "$W/zweig" log --format="%an %ae %cn %ce %B" | grep -qF -e "$(whoami)"'
sed -i.alt 's/"size": /"size": 1/' "$W/zweig/update-vorschau-armv6.json"
rm -f "$W/zweig/"*.alt
check "GitHub-Seite prüft die Unterschrift" '! env -u EINK_DIST PATH="$W/bin:$PATH" "$rel/ausgabe.sh" "$W/zweig" >>"$W/log" 2>&1'
check "Privater Schlüssel auch danach nirgends" '! grep -rqF -e "$secret" "$W" --exclude="*.keychain-db*"'
[ "$fails" = 0 ] || tail -20 "$W/log"
echo "== $fails Fehler"
[ "$fails" = 0 ]
