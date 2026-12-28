#!/bin/bash
# Stellt einen vorhandenen Rahmen auf den Startwächter (eink-launch) mit
# automatischen Updates um. Geht von beiden Ständen aus:
#   - alte Version mit eink-server und eink-client
#   - eink.service, die das Programm direkt startet
# Auf dem Rahmen als root ausführen. Ohne --anwenden wird nur angezeigt.
#
#   install-bestand.sh --programm ./eink [--daten ORDNER] [--nutzer NAME]
#                      [--env DATEI] [--anwenden]            umstellen
#   install-bestand.sh --zurueck [--mit-daten] [--anwenden]  Zustand davor
#   install-bestand.sh --teil NAME [--anwenden]              Zusatz dazunehmen
#   install-bestand.sh --teil NAME --zurueck [--anwenden]    Zusatz entfernen
#
# Zusätze: journald (Protokoll begrenzen), avahi (Rahmen finden sich),
# fernzugriff (VPN aus der Oberfläche). Energie: energie/eink-energie.
#
# Vorher sichert das Skript alles, was es ändert, nach /var/lib/eink-umstieg.
# Scheitert ein Schritt oder meldet sich das neue Programm nicht, stellt es den
# Zustand davor selbst wieder her. --zurueck lässt die Daten, wie sie sind;
# --mit-daten setzt auch Seiten, Plan und Einstellungen auf den Stand davor.
# WLAN, SSH und VPN bleiben unberührt. Die Dateien aus diesem Ordner müssen
# danebenliegen.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# Nur für den Test: anderer Wurzelordner, systemctl als Attrappe.
root=${DESTDIR:-}
program='' data='' user='' env='' part='' apply='' back='' with_data='' changing='' rc=0
wait_s=${EINK_WAIT_S:-180}
settle_s=${EINK_SETTLE_S:-20}

die() { echo "Fehler: $*" >&2; exit 1; }
while [ $# -gt 0 ]; do
    case $1 in
    --programm) program=${2:?}; shift ;;
    --daten) data=${2:?}; shift ;;
    --nutzer) user=${2:?}; shift ;;
    --env) env=${2:?}; shift ;;
    --teil) part=${2:?}; shift ;;
    --anwenden) apply=1 ;;
    --zurueck) back=1 ;;
    --mit-daten) with_data=1 ;;
    *) die "unbekannt: $1" ;;
    esac
    shift
done
case $part in '' | journald | avahi | fernzugriff) ;; *) die "--teil: journald, avahi oder fernzugriff" ;; esac

base=$root/var/lib/eink-umstieg
keep=$base/${part:+teil-}${part:-umstieg}
units=$root/etc/systemd/system
lib=$root/usr/lib/eink
opt=$root/opt/eink

# --- Hilfen ------------------------------------------------------------------

sc() {
    if [ -z "$root" ]; then systemctl "$@"
    elif [ -n "${EINK_SYSTEMCTL:-}" ]; then "$EINK_SYSTEMCTL" "$@"
    fi
}
run() {
    echo "+ $*"
    [ -n "$apply" ] || return 0
    if [ "$1" = systemctl ]; then shift; sc "$@"; else "$@"; fi
}
# Inhalt von stdin nach $1 mit Rechten $2.
put() {
    echo "+ schreibe $1"
    if [ -n "$apply" ]; then
        install -m "$2" /dev/null "$1"
        cat >"$1"
    else
        cat >/dev/null
    fi
}
folder() { [ -d "$1" ] || run install -d -m "${2:-755}" "$1"; }
exists() { [ -e "$1" ] || [ -L "$1" ]; }
unit_exists() { [ -e "$units/$1" ] || [ -e "$root/lib/systemd/system/$1" ] || [ -e "$root/usr/lib/systemd/system/$1" ]; }

# --- Sichern und zurück ------------------------------------------------------

# Pfad (ohne führenden /) merken: Kopie, oder dass es ihn nicht gab. Endet er
# auf /, ist es ein gemeinsamer Ordner: Gab es ihn schon, bleibt er in Ruhe.
remember() {
    if [ "${1%/}" != "$1" ]; then
        [ -d "$root/$1" ] || remember "${1%/}"
        return
    fi
    local up=$1
    while [ "$up" != . ]; do
        up=$(dirname "$up")
        if grep -qxF "fehlt $up" "$new/liste"; then return 0; fi
    done
    if exists "$root/$1"; then
        mkdir -p "$new/dateien/$(dirname "$1")"
        cp -a "$root/$1" "$new/dateien/$1"
        echo "da $1" >>"$new/liste"
    else
        echo "fehlt $1" >>"$new/liste"
    fi
}
# save <dienste> -- <pfade>
save() {
    echo "+ sichere den Zustand davor nach $keep"
    [ -n "$apply" ] || return 0
    new=$keep.neu
    rm -rf "${new:?}"
    (umask 077 && mkdir -p "$new/dateien")
    chmod 700 "$base"
    : >"$new/liste"
    : >"$new/dienste"
    while [ "$1" != -- ]; do
        if unit_exists "$1"; then
            echo "$1 $(sc is-enabled "$1" 2>/dev/null || true) $(sc is-active "$1" 2>/dev/null || true)" >>"$new/dienste"
        fi
        shift
    done
    shift
    local p
    for p; do remember "$p"; done
    if [ -d "$opt/versions" ]; then ls "$opt/versions" >"$new/versionen"; fi
    sync
    mv "$new" "$keep"
    sync
}
# shellcheck disable=SC2012 # Feste Pfade; stat heißt überall anders.
look() { ls -ldn "$1" | awk '{ print $1, $3, $4 }'; }
same() {
    exists "$2" && [ "$(look "$1")" = "$(look "$2")" ] || return 1
    if [ -L "$1" ]; then [ "$(readlink "$1")" = "$(readlink "$2")" ]; else diff -r "$1" "$2" >/dev/null 2>&1; fi
}
restore_files() {
    local was path to v
    while read -r was path; do
        to=$root/$path
        if [ "$was" = fehlt ]; then
            if exists "$to"; then run rm -rf "${to:?}"; fi
        elif ! same "$keep/dateien/$path" "$to"; then
            # Erst kopieren, dann tauschen: Bei voller Karte bleibt das Alte stehen.
            run rm -rf "${to:?}.neu"
            folder "$(dirname "$to")"
            run cp -a "$keep/dateien/$path" "$to.neu" && run rm -rf "${to:?}" && run mv "$to.neu" "$to"
        fi || failed=1
    done <"$keep/liste"
    # Versionen, die erst nach der Umstellung dazukamen.
    if [ -f "$keep/versionen" ] && [ -d "$opt/versions" ]; then
        for v in "$opt"/versions/*; do
            exists "$v" || continue
            grep -qxF "${v##*/}" "$keep/versionen" || run rm -rf "${v:?}"
        done
    fi
}
restore_units() {
    local unit enabled active
    while read -r unit enabled active; do
        case $enabled in
        enabled) run systemctl enable "$unit" || failed=1 ;;
        disabled) run systemctl disable "$unit" || failed=1 ;;
        esac
        if [ "$active" = active ]; then run systemctl start "$unit" || failed=1; fi
    done <"$keep/dienste"
}
schema() { sed -n 's/^  "version": *\([0-9]*\),\{0,1\} *$/\1/p' "$1" 2>/dev/null | head -n 1; }
save_data() {
    echo "+ sichere Seiten, Plan und Einstellungen"
    [ -n "$apply" ] || return 0
    local f
    mkdir "$keep/daten.neu"
    for f in "$data"/*.json; do
        [ ! -f "$f" ] || cp -a "$f" "$keep/daten.neu/"
    done
    [ ! -d "$data/designs" ] || cp -a "$data/designs" "$keep/daten.neu/"
    printf '%s\n' "$data" >"$keep/datenordner"
    mv "$keep/daten.neu" "$keep/daten"
    sync
}
restore_data() {
    [ -d "$keep/daten" ] || return 0
    local f name to
    to=$(cat "$keep/datenordner")
    for f in "$keep"/daten/*.json; do
        [ -f "$f" ] || continue
        name=${f##*/}
        cmp -s "$f" "$to/$name" && continue
        # Zähler und Bildzustand des Displays stimmen weiter, solange die alte
        # Version sie lesen kann.
        case $name in
        wear.json | panel.json | state.json | diary.json)
            if [ -s "$to/$name" ] && [ "$(schema "$f")" = "$(schema "$to/$name")" ]; then continue; fi ;;
        esac
        run cp -a "$f" "$to/$name.neu" && run mv -f "$to/$name.neu" "$to/$name" || failed=1
    done
    if [ -d "$keep/daten/designs" ]; then run cp -a "$keep/daten/designs/." "$to/designs/" || failed=1; fi
}
# undo <teil|umstieg> [daten]
undo() {
    set +e
    # Der Rückweg läuft immer zu Ende.
    trap '' INT TERM HUP
    failed=''
    keep=$base/$1
    case $1 in
    teil-journald)
        restore_files
        run systemctl restart systemd-journald.service || failed=1
        ;;
    teil-avahi) restore_files ;;
    teil-fernzugriff)
        run systemctl disable eink-fernzugriff-start.service
        restore_files
        run systemctl daemon-reload || failed=1
        ;;
    umstieg)
        run systemctl disable --now eink-rescue.timer
        run systemctl stop eink-rescue.service
        run systemctl disable --now eink.service
        restore_files
        [ -z "${2:-}" ] || restore_data
        run systemctl daemon-reload || failed=1
        restore_units
        ;;
    esac
    if [ -n "$failed" ]; then
        echo "Fehler: nicht alles ließ sich zurücksetzen, die Sicherung bleibt in $keep" >&2
        return 1
    fi
    # Eine Sicherung gilt für genau einen Rückweg.
    run rm -rf "${base:?}/letzte" && run mv "$keep" "$base/letzte"
}
guard() {
    trap '' HUP
    trap 'exit 130' INT TERM
    trap 'rc=$?; trap - EXIT; if [ -n "$changing" ]; then echo "Abgebrochen, der Zustand davor kommt zurück." >&2; undo "$changing" daten; rc=1; fi; exit $rc' EXIT
}
own_vpn() {
    local v
    for v in netbird tailscale wireguard; do
        [ ! -f "$root/var/lib/eink-fernzugriff/$v" ] || die "Der Rahmen hat selbst ein VPN eingerichtet ($v). Erst unter Gerät, Von unterwegs erreichbar entfernen."
    done
}

[ -z "$apply" ] || [ -n "$root" ] || [ "$(id -u)" = 0 ] || die "bitte mit sudo starten"
[ -n "$apply" ] || echo "Nur Anzeige. Mit --anwenden wird es ausgeführt."

if [ -n "$back" ]; then
    [ -d "$keep" ] || die "keine Sicherung in $keep, hier wurde nichts umgestellt"
    case $part in '' | fernzugriff) own_vpn ;; esac
    if [ -z "$part" ]; then
        for p in fernzugriff avahi journald; do
            if [ -d "$base/teil-$p" ]; then undo "teil-$p" || exit 1; fi
        done
        undo umstieg "$with_data" || exit 1
    else
        undo "teil-$part" || exit 1
    fi
    [ -z "$apply" ] || echo "Fertig, es gilt wieder der Zustand davor."
    exit 0
fi
[ ! -d "$keep" ] || die "schon erledigt oder abgebrochen, die Sicherung liegt in $keep. Erst --zurueck"

# --- Zusätze -----------------------------------------------------------------

if [ -n "$part" ]; then
    guard
    # Erst nach dem Sichern gibt es etwas zurückzunehmen.
    begin() { [ -z "$apply" ] || changing=teil-$part; }
    case $part in
    journald)
        save -- etc/systemd/journald.conf.d/ etc/systemd/journald.conf.d/eink.conf
        begin
        folder "$root/etc/systemd/journald.conf.d"
        run install -m 644 "$here/journald/eink.conf" "$root/etc/systemd/journald.conf.d/eink.conf"
        run systemctl restart systemd-journald.service
        ;;
    avahi)
        [ -d "$root/etc/avahi" ] || die "avahi-daemon ist nicht installiert"
        save -- etc/avahi/services/ etc/avahi/services/eink.service
        begin
        # avahi beobachtet den Ordner selbst. eink.local meldet das Programm an
        # (homename.rs), dafür ist hier nichts einzurichten.
        folder "$root/etc/avahi/services"
        run install -m 644 "$here/avahi/eink.service" "$root/etc/avahi/services/eink.service"
        ;;
    fernzugriff)
        conf=$units/eink.service.d/bestand.conf
        [ -f "$conf" ] || die "erst den Rahmen umstellen"
        user=$(sed -n 's/^User=//p' "$conf")
        data=$(sed -n 's/^Environment=EINK_DATA_DIR=//p' "$conf")
        rules=etc/polkit-1/rules.d
        [ -d "$root/$rules" ] || die "polkit ist nicht installiert"
        save -- usr/lib/eink/eink-fernzugriff usr/lib/eink/fernzugriff "$rules/51-eink-fernzugriff.rules" \
            etc/systemd/system/eink-fernzugriff@.service etc/systemd/system/eink-fernzugriff-start.service \
            etc/systemd/system/eink-fernzugriff-start.service.d var/lib/eink-fernzugriff run/eink-fernzugriff
        begin
        run install -d -m 755 "$lib/fernzugriff" "$lib/fernzugriff/schluessel" "$units/eink-fernzugriff-start.service.d"
        run install -m 755 "$here/fernzugriff/eink-fernzugriff" "$lib/eink-fernzugriff"
        run install -m 644 "$here"/fernzugriff/schluessel/* "$lib/fernzugriff/schluessel/"
        run install -m 644 "$here"/fernzugriff/systemd/*.service "$units/"
        put "$units/eink-fernzugriff-start.service.d/bestand.conf" 644 <<CONF
[Unit]
ConditionPathExists=|$data/zuruecksetzen.json
[Service]
Environment=EINK_DATA_DIR=$data
CONF
        sed "s/subject\.user !== \"eink\"/subject.user !== \"$user\"/" "$here/fernzugriff/51-eink-fernzugriff.rules" |
            put "$root/$rules/51-eink-fernzugriff.rules" 644
        run systemctl daemon-reload
        run systemctl enable eink-fernzugriff-start.service
        ;;
    esac
    changing=''
    [ -z "$apply" ] || echo "Fertig: $part. Rückweg: $0 --teil $part --zurueck --anwenden"
    exit 0
fi

# --- Umstellen ---------------------------------------------------------------

old=$units/eink.service
tz=''
if [ -f "$old" ]; then
    ! grep -q '^ExecStart=.*eink-launch' "$old" || die "dieser Rahmen startet schon über eink-launch"
    # Läuft das Programm schon direkt, stehen Ordner und Nutzer in der Unit.
    has=$(sed -n 's/^ExecStart=.*--data[ =]\([^ ]*\).*/\1/p' "$old")
    [ -z "$has" ] || [ -z "$data" ] || [ "$has" = "$data" ] || die "--daten passt nicht: der Dienst benutzt $has"
    data=${data:-$has}
    has=$(sed -n 's/^User=//p' "$old")
    [ -z "$has" ] || [ -z "$user" ] || [ "$has" = "$user" ] || die "--nutzer passt nicht: der Dienst läuft als $has"
    user=${user:-$has}
    tz=$(sed -n 's/^Environment="\{0,1\}TZ=\([A-Za-z0-9_/+-]*\).*/\1/p' "$old")
fi
[ -f "$program" ] || die "--programm fehlt"
[ -x "$program" ] || die "$program ist nicht ausführbar (chmod +x)"
[ -d "$data" ] || die "--daten: Ordner nicht gefunden"
data=$(cd "$data" && pwd)
case $data in *[[:space:]%]*) die "Leerzeichen oder % im Datenpfad gehen nicht" ;; esac
[[ $user =~ ^[a-z_][a-z0-9_-]*$ ]] || die "--nutzer fehlt oder ist ungültig"
id "$user" >/dev/null 2>&1 || die "Nutzer $user gibt es nicht"
[ "$user" != root ] || die "der Dienst läuft nicht als root"
[ -z "$env" ] || [ -f "$env" ] || die "--env: Datei nicht gefunden"
version=$("$program" --version | awk '{print $NF}') || die "das Programm startet hier nicht (falsches Gerät?)"
[[ $version =~ ^[0-9][A-Za-z0-9.+-]*$ ]] || die "unlesbare Version: $version"
for d in "$opt" "$opt/versions" "$opt/versions/$version"; do
    [ ! -d "$d" ] || [ -n "$(find "$d" -maxdepth 0 -user "$user")" ] || die "$d gehört nicht $user"
done
there=$opt/versions/$version/eink
if [ -f "$there" ] && ! cmp -s "$program" "$there"; then die "Version $version liegt schon mit anderem Inhalt in $opt/versions"; fi
if [ -z "$root" ] && command -v ss >/dev/null; then
    used=$(ss -Hltnp 'sport = :80' 2>/dev/null || true)
    [ -z "$used" ] || [[ $used == *eink* ]] || die "Port 80 ist belegt: $used"
fi
echo "Version $version, Daten $data, Nutzer $user"

guard
now=$(readlink "$opt/current" 2>/dev/null || true)
paths=(opt/eink/ opt/eink/versions/ "opt/eink/versions/$version" ${now:+"opt/eink/versions/${now##*/}"}
    opt/eink/{current,previous,pending,use-base,attempts,stops,healthy,failed,seen,checked}
    usr/lib/eink/ usr/lib/eink/{eink,eink-launch,eink-rescue}
    etc/eink/ etc/eink/env etc/systemd/system.conf.d/ etc/systemd/system.conf.d/eink-watchdog.conf
    etc/systemd/system/{eink.service,eink.service.d,eink-rescue.service,eink-rescue.service.d,eink-rescue.timer}
    run/eink/)
save eink.service eink-server.service eink-client.service eink-rescue.timer -- "${paths[@]}"
[ -z "$apply" ] || changing=umstieg

# Nur anhalten: Fällt jetzt der Strom aus, startet noch das Bisherige.
for u in eink-client.service eink-server.service eink.service; do
    if unit_exists "$u"; then run systemctl stop "$u"; fi
done
save_data

run rm -rf "$units/eink.service.d" "$units/eink-rescue.service.d"
folder "$lib"
folder "$root/etc/systemd/system.conf.d"
folder "$root/etc/eink" 700
run install -d -m 755 "$units/eink.service.d" "$units/eink-rescue.service.d"
run install -m 755 "$program" "$lib/eink"
run install -m 755 "$here/eink-launch" "$here/eink-rescue" "$lib/"
# Gehört dem Dienst, damit er sich selbst aktualisieren kann.
for d in "$opt" "$opt/versions" "$opt/versions/$version"; do
    [ -d "$d" ] || run install -d -m 755 -o "$user" "$d"
done
[ -f "$there" ] || run install -m 755 -o "$user" "$program" "$there"
run rm -f "$opt"/{previous,pending,use-base,attempts,stops,healthy}
run ln -sfn "versions/$version" "$opt/current"
run chown -h "$user" "$opt/current"
# Der bisherige Stand bleibt als Ausweichversion.
if [ -n "$now" ] && [ "$now" != "versions/$version" ] && [ -x "$opt/$now/eink" ]; then
    run ln -sfn "$now" "$opt/previous"
    run chown -h "$user" "$opt/previous"
fi
run install -m 644 "$here/systemd/eink-rescue.service" "$here/systemd/eink-rescue.timer" "$units/"
run install -m 644 "$here/systemd/eink-watchdog.conf" "$root/etc/systemd/system.conf.d/"
# Die leere Zeile verwirft /var/lib/eink aus der Unit: Fehlt ein Ordner aus
# ReadWritePaths, startet systemd den Dienst gar nicht.
put "$units/eink.service.d/bestand.conf" 644 <<CONF
[Service]
User=$user
Environment=EINK_DATA_DIR=$data
${tz:+Environment=TZ=$tz
}# Das WLAN dieses Rahmens ist von Hand eingerichtet.
UnsetEnvironment=EINK_MANAGE_DEVICE
ReadWritePaths=
ReadWritePaths=/opt/eink $data
CONF
put "$units/eink-rescue.service.d/bestand.conf" 644 <<CONF
[Service]
User=$user
Environment=EINK_DATA_DIR=$data
CONF
if [ -n "$env" ]; then
    # Port und Ordner bestimmt die Unit. Kann Zugangsdaten enthalten: nur root.
    { grep -Ev '^[[:space:]]*(export[[:space:]]+)?(PORT|DATA_DIR|EINK_DATA_DIR|EINK_ROOT|EINK_BASE)=' "$env" || true; } |
        put "$root/etc/eink/env" 600
fi
run install -m 644 "$here/systemd/eink.service" "$units/"

run systemctl daemon-reload
run systemctl enable eink.service
for u in eink-client.service eink-server.service; do
    if unit_exists "$u"; then run systemctl disable "$u"; fi
done
run systemctl start eink.service
run systemctl enable --now eink-rescue.timer
if [ -z "$apply" ]; then exit 0; fi

# Antwortet genau diese Version? eink-launch könnte schon ausgewichen sein.
healthy() {
    local ran=''
    "$lib/eink" healthcheck --port 80 >/dev/null 2>&1 || return 1
    [ ! -f "$root/run/eink/running" ] || read -r ran _ <"$root/run/eink/running"
    [ "$ran" = "$version" ]
}
echo "warte auf das neue Programm (höchstens $wait_s s)"
end=$((SECONDS + wait_s))
until healthy; do
    [ $SECONDS -lt $end ] || { echo "Keine Antwort. Protokoll: journalctl -u eink" >&2; exit 1; }
    sleep 3
done
# Ein Absturz kurz nach dem Start zählt auch.
sleep "$settle_s"
healthy || { echo "Das neue Programm läuft nicht stabil. Protokoll: journalctl -u eink" >&2; exit 1; }
changing=''
echo "Fertig: http://$(hostname).local"
echo "Rückweg: $0 --zurueck --anwenden"
echo "Der Hardware-Watchdog gilt ab dem nächsten Neustart. Strom sparen: $here/energie/eink-energie"
