#!/bin/bash
# Prüft install-bestand.sh ohne Pi: Wurzelordner, systemctl und Programm sind
# Attrappen. Der Ordner bleibt unter $TMPDIR liegen, das System räumt ihn auf.
set -u
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d) || exit 1
me=$(id -un) bad=0 n=0
ok() { n=$((n + 1)); if eval "$2"; then echo "gut     $1"; else echo "FEHLER  $1"; bad=$((bad + 1)); fi; }
export EINK_WAIT_S=1 EINK_SETTLE_S=0

# Merkt sich je Dienst, ob er eingeschaltet ist und läuft (an=1, laeuft=1).
cat >"$tmp/systemctl" <<'S'
#!/bin/bash
st=$DESTDIR.dienste
verb=$1; shift
now=''; [ "${1:-}" != --now ] || { now=1; shift; }
read -r an laeuft 2>/dev/null <"$st/$1" || { an=0; laeuft=0; }
case $verb in
is-enabled) [ "$an" = 1 ] && echo enabled || { echo disabled; exit 1; } ;;
is-active) [ "$laeuft" = 1 ] && echo active || { echo inactive; exit 3; } ;;
enable) [ -e "$DESTDIR/etc/systemd/system/$1" ] || exit 1; an=1; [ -z "$now" ] || laeuft=1 ;;
disable) an=0; [ -z "$now" ] || laeuft=0 ;;
stop) laeuft=0 ;;
start | restart)
    if [ "$1" = eink.service ] && grep -q eink-launch "$DESTDIR/etc/systemd/system/eink.service"; then
        [ ! -e "$DESTDIR.startfehler" ] || exit 1
        mkdir -p "$DESTDIR/run/eink"
        echo "$(cat "$DESTDIR.andere-version" 2>/dev/null || basename "$(readlink "$DESTDIR/opt/eink/current")") 5" >"$DESTDIR/run/eink/running"
        # Das neue Programm schreibt sofort in seine Daten.
        echo '{ "neu": true }' >"$(cat "$DESTDIR.daten")/plan.json"
    fi
    laeuft=1 ;;
*) exit 0 ;;
esac
case $1 in eink*) echo "$an $laeuft" >"$st/$1" ;; esac
exit 0
S
chmod +x "$tmp/systemctl"
export EINK_SYSTEMCTL=$tmp/systemctl
# Programm $1 mit Version $2; antwortet, solange $DESTDIR.krank fehlt.
program() {
    printf '#!/bin/sh\ncase $1 in --version) echo "eink %s" ;; healthcheck) [ ! -e "$DESTDIR.krank" ] ;; esac\n' "$2" >"$1"
    chmod 755 "$1"
}
program "$tmp/eink" 2.0.0-dev9

common() {
    r=$tmp/$1
    export DESTDIR=$r
    mkdir -p "$r/opt" "$r/etc/systemd/system" "$r/etc/systemd/journald.conf.d" "$r/etc/avahi/services" "$r/etc/polkit-1/rules.d" \
        "$r/home/daten/designs/history" "$r/usr/lib" "$r/run" "$r/var/lib" "$r.dienste"
    echo fremd >"$r/etc/systemd/journald.conf.d/anderes.conf"
    data=$r/home/daten
    echo "$data" >"$r.daten"
    old_data
    echo seite >"$data/designs/a.json"
    for u in eink-server eink-client; do
        echo "[Service] # $u" >"$r/etc/systemd/system/$u.service"
        echo "0 0" >"$r.dienste/$u.service"
    done
}
old_data() { echo '{ "alt": true }' >"$data/plan.json"; echo '{ "full": 7 }' >"$data/wear.json"; }
go() {
    common "$1"
    for u in eink-server eink-client; do echo "1 1" >"$r.dienste/$u.service"; done
    printf 'PORT=5000\nexport DATA_DIR=/x\nGEHEIM=1\n' >"$r/home/.env"
    call=(--programm "$tmp/eink" --daten "$data" --nutzer "$me" --env "$r/home/.env")
}
direct() {
    common "$1"
    for v in dev4 dev5; do
        mkdir -p "$r/opt/eink/versions/2.0.0-$v"
        program "$r/opt/eink/versions/2.0.0-$v/eink" "2.0.0-$v"
    done
    ln -s versions/2.0.0-dev5 "$r/opt/eink/current"
    printf '[Service]\nUser=%s\nEnvironment=TZ=Europe/Berlin\nExecStart=/opt/eink/current/eink serve --data %s --port 80\n' \
        "$me" "$data" >"$r/etc/systemd/system/eink.service"
    echo "1 1" >"$r.dienste/eink.service"
    call=(--programm "$tmp/eink")
}
# Inhalt, Rechte, Verweise und laufende Dienste; die Sicherung selbst zählt nicht.
state() {
    (cd "$r" && find . -path ./var/lib/eink-umstieg -prune -o -print | LC_ALL=C sort | while IFS= read -r f; do
        # shellcheck disable=SC2012
        printf '%s %s ' "$f" "$(ls -ldn "$f" | awk '{ print $1, $3, $4 }')"
        if [ -L "$f" ]; then readlink "$f"; elif [ -f "$f" ]; then cksum <"$f"; else echo; fi
    done)
    grep -H 1 "$r.dienste"/* | sed 's|.*/||'
}
b() { bash "$here/install-bestand.sh" "$@" >"$r.ausgabe" 2>&1; }
like() { state | diff "$r.$1" - >"$r.unterschied"; }

for kind in go direct; do
    echo "== $kind"
    $kind "$kind"
    state >"$r.vorher"
    b "${call[@]}"; rc=$?
    ok "Trockenlauf gelingt und ändert nichts" '[ $rc = 0 ] && like vorher && [ ! -e "$r/var/lib/eink-umstieg" ]'
    b "${call[@]}" --anwenden; rc=$?
    ok "Umstellen gelingt" '[ $rc = 0 ]'
    ok "Unit startet den Startwächter" 'grep -q "^ExecStart=/usr/lib/eink/eink-launch serve" "$r/etc/systemd/system/eink.service"'
    conf=$r/etc/systemd/system/eink.service.d/bestand.conf
    ok "Nutzer und Daten stimmen" 'grep -qx "User=$me" "$conf" && grep -qx "Environment=EINK_DATA_DIR=$data" "$conf"'
    ok "nur vorhandene Ordner sind beschreibbar" 'grep -qx "ReadWritePaths=" "$conf" && grep -qx "ReadWritePaths=/opt/eink $data" "$conf"'
    ok "neue Version läuft, Grundversion liegt bereit" '[ "$(readlink "$r/opt/eink/current")" = versions/2.0.0-dev9 ] && cmp -s "$tmp/eink" "$r/usr/lib/eink/eink"'
    ok "alte Dienste aus, neue an" '[ "$(grep -H 1 "$r.dienste"/* | sed "s|.*/||" | tr "\n" ",")" = "eink-rescue.timer:1 1,eink.service:1 1," ]'
    if [ $kind = go ]; then
        ok "Zugangsdaten ohne Port und Ordner, nur für root" '[ "$(cat "$r/etc/eink/env")" = GEHEIM=1 ] && [ -n "$(find "$r/etc/eink/env" -perm 600)" ]'
    else
        ok "Zeitzone übernommen, alte Version als Ausweg" 'grep -qx "Environment=TZ=Europe/Berlin" "$conf" && [ "$(readlink "$r/opt/eink/previous")" = versions/2.0.0-dev5 ]'
        ok "keine Datei mit Zugangsdaten" '[ ! -e "$r/etc/eink/env" ]'
    fi
    b "${call[@]}" --anwenden; rc=$?
    ok "zweites Umstellen wird abgelehnt" '[ $rc != 0 ] && grep -q "Erst --zurueck" "$r.ausgabe"'

    # Zusätze einzeln an und aus.
    for p in journald avahi fernzugriff; do
        state >"$r.umgestellt"
        b --teil $p; ok "$p: Trockenlauf ändert nichts" 'like umgestellt'
        b --teil $p --anwenden; rc=$?
        ok "$p: an" '[ $rc = 0 ] && ! like umgestellt'
        [ $p != fernzugriff ] || ok "polkit gilt für den Nutzer des Rahmens" 'grep -q "subject.user !== \"$me\"" "$r/etc/polkit-1/rules.d/51-eink-fernzugriff.rules"'
        b --teil $p --zurueck --anwenden; rc=$?
        ok "$p: genau zurück" '[ $rc = 0 ] && like umgestellt'
        b --teil $p --anwenden
    done
    mkdir -p "$r/var/lib/eink-fernzugriff"
    echo >"$r/var/lib/eink-fernzugriff/netbird"
    b --zurueck --anwenden; rc=$?
    ok "selbst eingerichtetes VPN hält den Rückweg auf" '[ $rc != 0 ] && grep -q "netbird" "$r.ausgabe"'
    mv "$r/var/lib/eink-fernzugriff/netbird" "$r.netbird"

    # Zwei Updates später: Die alte Version ist aufgeräumt.
    [ $kind = go ] || mv "$r/opt/eink/versions/2.0.0-dev5" "$r.dev5"
    mkdir "$r/opt/eink/versions/2.1.0"
    program "$r/opt/eink/versions/2.1.0/eink" 2.1.0
    ln -sfn versions/2.1.0 "$r/opt/eink/current"
    echo 2.0.0-dev9 >"$r/opt/eink/failed"
    echo '{ "full": 9 }' >"$data/wear.json"
    state >"$r.spaeter"
    b --zurueck; ok "Rückweg: Trockenlauf ändert nichts" 'like spaeter'
    b --zurueck --anwenden; rc=$?
    ok "Rückweg lässt die Daten stehen" '[ $rc = 0 ] && grep -q neu "$data/plan.json" && grep -q 9 "$data/wear.json"'
    old_data
    ok "Rückweg: Programme, Units, Dienste wie davor" 'like vorher'
    b --zurueck --anwenden; rc=$?
    ok "zweiter Rückweg wird abgelehnt" '[ $rc != 0 ]'
    b "${call[@]}" --anwenden; rc=$?
    ok "danach geht Umstellen wieder" '[ $rc = 0 ]'
    b --zurueck --mit-daten --anwenden; rc=$?
    ok "Rückweg mit Daten: alles wie davor" '[ $rc = 0 ] && like vorher'

    # Störungen beim Umstellen.
    for f in krank startfehler andere-version; do
        $kind "$kind-$f"
        echo 2.0.0-dev5 >"$r.$f"
        state >"$r.vorher"
        b "${call[@]}" --anwenden; rc=$?
        ok "$f: scheitert und stellt selbst zurück" '[ $rc != 0 ] && like vorher && grep -q "der Zustand davor kommt" "$r.ausgabe"'
    done
    $kind "$kind-paket"
    state >"$r.vorher"
    mkdir "$r.paket"
    cp "$here/install-bestand.sh" "$here/eink-launch" "$here/eink-rescue" "$r.paket/"
    bash "$r.paket/install-bestand.sh" "${call[@]}" --anwenden >"$r.ausgabe" 2>&1; rc=$?
    ok "fehlende Datei mittendrin: stellt selbst zurück" '[ $rc != 0 ] && like vorher && grep -q "der Zustand davor kommt" "$r.ausgabe"'
done

echo "== falsche Angaben"
direct falsch
b --programm "$tmp/eink" --daten "$tmp" --anwenden; rc=$?
ok "anderer Datenordner als der Dienst" '[ $rc != 0 ] && grep -q "passt nicht" "$r.ausgabe"'
program "$tmp/gleich" 2.0.0-dev5
echo "# anders" >>"$tmp/gleich"
b --programm "$tmp/gleich" --anwenden; rc=$?
ok "gleiche Version mit anderem Inhalt" '[ $rc != 0 ] && [ ! -e "$r/var/lib/eink-umstieg" ]'
echo "$n Prüfungen, $bad Fehler ($tmp)"
[ "$bad" = 0 ]
