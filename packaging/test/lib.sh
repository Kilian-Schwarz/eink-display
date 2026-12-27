# shellcheck shell=bash
# Gemeinsames für die Fehlertests. Wird von fehlertest.sh eingebunden.
#
# Echt sind eink-launch, eink-rescue und der Updater aus eink-device. Nachgebaut
# sind GitHub (server.py), systemd (dienst) und die Versionen (kleine Skripte).
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
LAUNCH=${EINK_LAUNCH:-$HERE/../eink-launch}
UPDATER=${EINK_TESTUPDATER:?Pfad zum gebauten testupdater}
# Auf dem Rahmen ist /bin/sh die dash.
SH=${EINK_SH:-$([ -x /bin/dash ] && echo /bin/dash || echo /bin/sh)}
OPENSSL=${OPENSSL:-$([ -x /opt/homebrew/bin/openssl ] && echo /opt/homebrew/bin/openssl || echo openssl)}
PROBE=${EINK_TEST_PROBE_S:-5}
WAIT=${EINK_TEST_WAIT_S:-60}

W=$(mktemp -d "${TMPDIR:-/tmp}/eink-test.XXXXXX")
fails=0
open=0
SERVICE=
SERVER=

ok() { echo "  ok     $*"; }
bad() { echo "  FEHLER $*"; fails=$((fails + 1)); }
# Fehlt noch in einem fremden Paket; mit EINK_STRENG=1 ein Fehler.
todo() { if [ "${EINK_STRENG:-0}" = 1 ]; then bad "$*"; else echo "  OFFEN  $*"; open=$((open + 1)); fi; }
check() { if eval "$2"; then ok "$1"; else bad "$1"; fi; }

cleanup() {
    power_cut
    [ -z "$SERVER" ] || kill "$SERVER" 2>/dev/null
    [ -z "${DISK:-}" ] || hdiutil detach -force "$DISK" >/dev/null 2>&1
    rm -rf "${W:?}"
}
trap cleanup EXIT
trap 'exit 1' TERM INT

# --- Rahmen --------------------------------------------------------------

# In den Zeilen selbst setzt erst das Programm die Variablen ein.
# shellcheck disable=SC2016
behaviour() {
    case $1 in
    gut) echo 'alive; sleep 1; healthy; run' ;;
    absturz) echo 'exit 101' ;;
    sofortende) echo 'exit 0' ;;
    haengt) echo 'trap "" TERM; while :; do sleep 1; done' ;;
    neustart) echo 'sleep 1; kill $PPID; run' ;;
    wandelt-absturz) echo 'migrate; echo kaputt >"$D/designs/a.json"; exit 139' ;;
    wandelt-gut) echo 'migrate; alive; sleep 1; healthy; run' ;;
    spaeter) echo '[ ! -e "$W/bombe" ] || exit 139; alive; sleep 1; healthy; run' ;;
    alles-stuerzt) echo '[ ! -e "$W/umfeld" ] || exit 1; alive; sleep 1; healthy; run' ;;
    bild) echo 'ende() { echo angefangen >"$W/bild"; sleep 3; echo fertig >"$W/bild"; exit 0; }; trap ende TERM; run' ;;
    esac
}

# program <version> <verhalten> <datenformat>
program() {
    cat <<PROG
#!/bin/sh
if [ "\$1" = --version ]; then echo "eink $1"; exit 0; fi
V=$1; FORMAT=$3; D=\$EINK_DATA_DIR; R=\$EINK_ROOT; W=$W
echo "\$V" >>"\$W/starts"
have=\$(sed -n 's/^  "version": \([0-9]*\)\$/\1/p' "\$D/schedule.json")
[ "\${have:-0}" -le "\$FORMAT" ] || echo "\$V liest Format \$have nicht" >>"\$W/unlesbar"
alive() { echo "\$V \$\$" >"\$W/alive.\$\$" && mv "\$W/alive.\$\$" "\$W/alive"; }
migrate() { printf '{\n  "plan": "neu",\n  "version": %s\n}' "\$FORMAT" >"\$D/x\$\$" && mv "\$D/x\$\$" "\$D/schedule.json"; }
healthy() { echo "\$V" >"\$R/h\$\$" && mv "\$R/h\$\$" "\$R/healthy"; }
trap 'exit 0' TERM
run() { while :; do alive; sleep 1; done; }
$(behaviour "$2")
PROG
}

# place <ordner> <version> <verhalten> <format>
place() {
    mkdir -p "$1"
    program "$2" "$3" "${4:-1}" >"$1/eink"
    chmod 755 "$1/eink"
}

data() {
    mkdir -p "$1/designs" "$1/uploaded_images"
    printf '{\n  "plan": "alt",\n  "version": 1\n}' >"$1/schedule.json"
    printf '{\n  "full": 100,\n  "version": 1\n}' >"$1/wear.json"
    printf '{\n  "name": "Seite A"\n}' >"$1/designs/a.json"
    printf 'nur ein Muster' >"$1/uploaded_images/foto.jpg"
    (cd "$1" && cat designs/a.json uploaded_images/foto.jpg | shasum) >"$W/daten"
}

# frame [verhalten der laufenden Version]: neuer Rahmen mit 1.0.0 und Grundversion 0.9.0
frame() {
    power_cut
    R=${EINK_TEST_ROOT:-$W/root}
    D=$W/data
    rm -rf "${W:?}/root" "${W:?}/data" "${W:?}/run" "${W:?}/www"
    rm -f "${W:?}"/{starts,unlesbar,alive,bombe,umfeld,bild,log}
    mkdir -p "$R/versions" "$W/run" "$W/www"
    data "$D"
    place "$R/versions/1.0.0" 1.0.0 "${1:-gut}" 1
    ln -sfn versions/1.0.0 "$R/current"
    place "$W/base" 0.9.0 gut 1
    [ -z "$SERVER" ] || kill "$SERVER" 2>/dev/null
    python3 "$HERE/server.py" "$W/www" &
    SERVER=$!
    disown "$SERVER"
    until [ -s "$W/www/PORT" ]; do sleep 0.1; done
    PORT=$(cat "$W/www/PORT")
}

# --- systemd -------------------------------------------------------------

# Restart=always samt ExecStopPost und SERVICE_RESULT.
dienst() {
    export EINK_ROOT="$R" EINK_BASE="$W/base/eink" EINK_DATA_DIR="$D" RUNTIME_DIRECTORY="$W/run"
    export EINK_PROBATION_S="$PROBE" EINK_STOP_S="${EINK_STOP_S:-4}" EINK_SHORT_S=1 EINK_CRASHES=3 EINK_STOPS=2
    while :; do
        "$SH" "$LAUNCH" serve 2>>"$W/log"
        code=$?
        if [ "$code" -eq 0 ]; then res=success; elif [ "$code" -gt 128 ]; then res=signal; else res=exit-code; fi
        SERVICE_RESULT=$res "$SH" "$LAUNCH" --stopped 2>>"$W/log"
        sleep 0.2
    done
}
power_on() {
    mkdir -p "$W/run"
    set -m
    dienst &
    SERVICE=$!
    set +m
    disown "$SERVICE"
}
# Alles auf einmal weg, der flüchtige Ordner auch.
power_cut() {
    [ -n "$SERVICE" ] && kill -9 -"$SERVICE" 2>/dev/null
    SERVICE=
    rm -rf "${W:?}/run"
    rm -f "${W:?}/alive"
}
# Wie `restart_soon`: SIGTERM an das laufende Programm.
restart() { kill "$(cut -d' ' -f2 "$W/alive")" 2>/dev/null; }

# settled <version>: läuft diese Version, ist sie bestätigt und bleibt sie es?
is_up() { [ "$(cut -d' ' -f1 "$W/alive" 2>/dev/null)" = "$1" ] && kill -0 "$(cut -d' ' -f2 "$W/alive")" 2>/dev/null; }
settled() {
    local n=0
    while [ "$n" -lt "$WAIT" ]; do
        if is_up "$1" && [ ! -e "$R/pending" ]; then
            sleep 1.5
            is_up "$1" && return 0
        fi
        sleep 0.5
        n=$((n + 1))
    done
    echo "    läuft: $(cat "$W/alive" 2>/dev/null), Starts: $(tail -8 "$W/starts" | tr '\n' ' ')"
    tail -5 "$W/log" | sed 's/^/    /'
    return 1
}
data_ok() {
    [ "$(cd "$D" && cat designs/a.json uploaded_images/foto.jpg | shasum)" = "$(cat "$W/daten")" ] || return 1
    ! grep -q "^$1 " "$W/unlesbar" 2>/dev/null || { [ "${2:-}" = zwischendurch ]; }
}
# Das Ziel jedes Falls: eine laufende Version mit unversehrten Daten.
endet_mit() {
    check "$2: am Ende läuft $1" "settled $1"
    check "$2: Daten unversehrt und lesbar" "data_ok $1"
}

# --- Veröffentlichung ----------------------------------------------------

keygen() {
    "$OPENSSL" genpkey -algorithm ed25519 -out "$W/$1.pem" 2>/dev/null
    "$OPENSSL" pkey -in "$W/$1.pem" -pubout -outform DER | tail -c 32 | xxd -p -c 64 >"$W/$1.pub"
}
keygen key

# publish <version> <verhalten> [format] [schlüssel] [ausgewiesene version]
publish() {
    place "$W/build" "$1" "$2" "${3:-1}"
    [ ! -e "$W/ersatz" ] || cp "$W/ersatz" "$W/build/eink"
    offer "$1" "${4:-key}" "${5:-$1}"
}
offer() {
    python3 "$HERE/../release/pack.py" "$W/build/eink" "$W/www/eink-$1.tar.gz"
    size=$(wc -c <"$W/www/eink-$1.tar.gz" | tr -d ' ')
    sum=$(shasum -a 256 "$W/www/eink-$1.tar.gz" | cut -d' ' -f1)
    printf 'eink-update-v2\n%s\ntest\nstabil\n%s\n%s\n4\nTest' "$1" "$size" "$sum" >"$W/msg"
    sig=$("$OPENSSL" pkeyutl -sign -rawin -inkey "$W/$2.pem" -in "$W/msg" | xxd -p -c 128)
    printf '{"version":"%s","notes":"Test","url":"https://github.com/eink-%s.tar.gz","signature":"%s","size":%s,"sha256":"%s"}' \
        "$3" "$1" "$sig" "$size" "$sum" >"$W/www/update-test.json"
}
# update <laufende version> [schritt]: Ende des Updaters in $rc, Text in $msg
update() {
    msg=$("$UPDATER" "$R" "$1" "$PORT" "$(cat "$W/key.pub")" ${2:+"$2"} 2>&1)
    rc=$?
}
