#!/bin/bash
# Fehlertest der Updates: ./fehlertest.sh [teil …]
#
#   strom      Stromausfall nach jedem Schritt des Einspielens
#   probe      Stromausfall zu zufälligen Zeiten während der Probe
#   abruf      Updateserver gestört, Datei kaputt, falsch signiert, falsches Gerät
#   start      neue Version stürzt ab, hängt, beendet sich, startet neu
#   daten      neue Version hat Daten umgeschrieben und fällt zurück
#   spaet      Absturz erst nach der Freigabe, alle Versionen kaputt
#   karte      Karte voll, Programmdatei verfault
#   rettung    der Updater selbst ist kaputt; Panelbild beim Beenden
#   kette      zwei Updates hintereinander, kaputte dritte, nur Ersatzadresse
#
# Ohne Angabe laufen alle Teile gleichzeitig, jeder für sich etwa eine Minute.
# Der Testupdater wird einmal gebaut:
#   cargo build --manifest-path test/updater/Cargo.toml
#   EINK_TESTUPDATER=…/debug/eink-testupdater ./fehlertest.sh
# Kürzer oder länger: EINK_TEST_PROBE_S (5), EINK_TEST_RUNDEN (8).
# Punkte mit OFFEN warten auf andere Pakete; EINK_STRENG=1 macht sie zu Fehlern.
PARTS="strom probe abruf start daten spaet karte rettung kette"
if [ $# -ne 1 ]; then
    [ $# -gt 0 ] || set -- $PARTS
    out=$(mktemp -d "${TMPDIR:-/tmp}/eink-out.XXXXXX")
    for p in "$@"; do
        ("$0" "$p" >"$out/$p" 2>&1; echo $? >"$out/$p.rc") &
    done
    wait
    rc=0
    for p in "$@"; do
        cat "$out/$p"
        [ "$(cat "$out/$p.rc")" = 0 ] || rc=1
    done
    rm -rf "${out:?}"
    exit $rc
fi
begin=$(date +%s)
. "$(dirname "$0")/lib.sh"
echo "== $1"

case $1 in
strom)
    # Schritt 8 ist das Umschalten: Erst danach darf die neue Version laufen.
    for step in 0 1 2 3 4 5 6 7 8; do
        frame
        publish 1.1.0 gut
        update 1.0.0 "$step"
        power_on
        if [ "$step" -lt 8 ]; then want=1.0.0; else want=1.1.0; fi
        endet_mit $want "Strom weg nach Schritt $step"
        [ "$step" = 4 ] || continue
        update 1.0.0
        restart
        endet_mit 1.1.0 "danach neuer Anlauf"
    done
    ;;
probe)
    n=0
    while [ "$n" -lt "${EINK_TEST_RUNDEN:-8}" ]; do
        n=$((n + 1))
        frame
        # Abwechselnd eine gute und eine, die Daten umschreibt und abstürzt.
        if [ $((n % 2)) = 0 ]; then publish 1.1.0 gut 2; want=1.1.0; else publish 1.1.0 wandelt-absturz 2; want=1.0.0; fi
        update 1.0.0
        for _ in 1 2; do
            power_on
            sleep "$((RANDOM % 3)).$((RANDOM % 10))"
            power_cut
        done
        power_on
        endet_mit $want "zweimal Strom weg während der Probe, Runde $n"
    done
    ;;
abruf)
    frame
    power_on
    settled 1.0.0
    publish 1.1.0 gut
    for mode in 404 429 500 haengt; do
        echo $mode >"$W/www/MODE"
        update 1.0.0
        check "Antwort $mode: nichts angefasst" '[ $rc = 1 ] && [ ! -e "$R/pending" ]'
    done
    rm -f "${W:?}/www/MODE"
    for mode in 404 kurz haengt; do
        echo $mode >"$W/www/MODE.archiv"
        update 1.0.0
        check "Archiv $mode: nichts angefasst" '[ $rc = 1 ] && [ ! -e "$R/pending" ] && [ -z "$(ls -A "$R/versions" | grep -v "^1.0.0$" | grep -v "^\.")" ]'
    done
    rm -f "${W:?}/www/MODE.archiv"
    keygen fremd
    publish 1.1.0 gut 1 fremd
    update 1.0.0
    check "fremder Schlüssel abgelehnt" '[ $rc = 1 ] && [[ $msg == *Unterschrift* ]]'
    publish 0.8.0 gut 1 key 1.2.0
    update 1.0.0
    check "alte Version als neue ausgegeben: abgelehnt" '[ $rc = 1 ] && [[ $msg == *Unterschrift* ]]'
    publish 0.8.0 gut
    update 1.0.0
    check "Rückstufung auf alte signierte Version: ignoriert" '[ $rc = 3 ]'
    # Programm für ein anderes Gerät: ein ELF-Kopf ohne passende Architektur.
    printf '\177ELF\002\001\001\000\000\000\000\000\000\000\000\000\002\000\363\000' >"$W/ersatz"
    publish 1.1.0 gut
    rm -f "${W:?}/ersatz"
    update 1.0.0
    check "falsche Architektur: vor dem Umschalten bemerkt" '[ $rc = 1 ] && [ ! -e "$R/pending" ]'
    withdraw
    update 1.0.0
    check "zurückgezogen: nichts zu tun" '[ $rc != 0 ] && [ ! -e "$R/pending" ]'
    endet_mit 1.0.0 "nach allen Störungen"
    publish 1.1.0 gut
    update 1.0.0
    check "gute Version danach installiert" '[ $rc = 0 ]'
    # Noch in der Probe: Der Rahmen steht zwischen zwei Updates.
    publish 1.2.0 gut
    update 1.0.0
    check "zweites Update während der Probe abgelehnt" '[ $rc = 1 ] && [ "$(readlink "$R/current")" = versions/1.1.0 ]'
    restart
    endet_mit 1.1.0 "erstes von zwei Updates"
    update 1.1.0
    restart
    endet_mit 1.2.0 "zweites Update"
    check "die vorige Version liegt bereit" '[ "$(readlink "$R/previous")" = versions/1.1.0 ] && [ -x "$R/versions/1.1.0/eink" ]'
    ;;
start)
    for how in absturz sofortende haengt; do
        frame
        publish 1.1.0 $how
        power_on
        settled 1.0.0
        update 1.0.0
        restart
        endet_mit 1.0.0 "neue Version: $how"
        update 1.0.0
        check "$how: wird nicht noch einmal genommen" '[ $rc = 3 ] && grep -qx 1.1.0 "$R/failed"'
    done
    publish 1.1.1 gut
    update 1.0.0
    restart
    endet_mit 1.1.1 "die nächste Version kommt trotzdem"
    # Startet den Dienst (oder den Pi) immer wieder selbst neu.
    frame
    publish 1.1.0 neustart
    update 1.0.0
    PROBE=30 power_on
    endet_mit 1.0.0 "neue Version löst dauernd Neustarts aus"
    ;;
daten)
    frame
    publish 1.1.0 wandelt-absturz 2
    power_on
    settled 1.0.0
    update 1.0.0
    restart
    endet_mit 1.0.0 "umgeschrieben und abgestürzt"
    check "Plan ist wieder der alte" 'grep -q alt "$D/schedule.json"'
    check "Stand der neuen Version aufgehoben" 'grep -q neu "$D/after-update/schedule.json"'
    check "Sicherung nur für den Dienst lesbar" '[ "$(stat -c %a "$D/before-update" 2>/dev/null || stat -f %Lp "$D/before-update")" = 700 ]'
    # Nach der Freigabe: nur das Unlesbare zurück, alles andere bleibt.
    frame
    publish 1.1.0 wandelt-gut 2
    power_on
    settled 1.0.0
    update 1.0.0
    restart
    check "umgeschrieben und gut" "settled 1.1.0"
    printf '{\n  "full": 200,\n  "version": 1\n}' >"$D/wear.json"
    printf '{\n  "name": "Seite B"\n}' >"$D/designs/b.json"
    program 1.1.0 absturz 2 >"$R/versions/1.1.0/eink"
    restart
    endet_mit 1.0.0 "Absturz Tage später"
    check "lesbarer Plan aus der Zeit davor" 'grep -q "\"version\": 1" "$D/schedule.json"'
    check "neue Seite des Nutzers bleibt" '[ -f "$D/designs/b.json" ]'
    check "Verschleißzähler läuft weiter" 'grep -q 200 "$D/wear.json"'
    # Halb geschriebene Datei.
    frame
    publish 1.1.0 spaeter 1
    power_on
    settled 1.0.0
    update 1.0.0
    restart
    settled 1.1.0
    printf '{\n  "plan": "al' >"$D/schedule.json"
    touch "$W/bombe"
    restart
    endet_mit 1.0.0 "abgeschnittene Datei"
    check "Datei wieder vollständig" 'grep -q alt "$D/schedule.json"'
    ;;
spaet)
    frame
    publish 1.1.0 spaeter
    power_on
    settled 1.0.0
    update 1.0.0
    restart
    check "zunächst freigegeben" "settled 1.1.0"
    touch "$W/bombe"
    restart
    endet_mit 1.0.0 "Absturzschleife nach der Freigabe"
    check "als gescheitert gemerkt" 'grep -qx 1.1.0 "$R/failed"'
    # Ein einzelner Absturz ist kein Grund.
    kill -9 "$(cut -d' ' -f2 "$W/alive")"
    endet_mit 1.0.0 "einzelner Absturz"
    # Beide Versionen kaputt: Grundversion.
    frame
    publish 1.1.0 spaeter
    power_on
    settled 1.0.0
    update 1.0.0
    restart
    settled 1.1.0
    program 1.0.0 absturz 1 >"$R/versions/1.0.0/eink"
    touch "$W/bombe"
    restart
    endet_mit 0.9.0 "beide Versionen kaputt, Grundversion"
    # Und von dort wieder nach oben.
    publish 1.2.0 gut
    update 0.9.0
    check "Grundversion installiert die nächste" '[ $rc = 0 ]'
    restart
    endet_mit 1.2.0 "Rückweg aus der Grundversion"
    # Ursache liegt außerhalb: alle stürzen ab, bis sie behoben ist.
    frame alles-stuerzt
    place "$W/base" 0.9.0 alles-stuerzt
    touch "$W/umfeld"
    power_on
    sleep 8
    check "alle Versionen stürzen ab: es wird weiter versucht" 'kill -0 "$SERVICE" && [ "$(sort -u "$W/starts" | wc -l)" -ge 2 ]'
    rm -f "${W:?}/umfeld"
    if settled 1.0.0 || settled 0.9.0; then ok "Ursache weg: läuft wieder"; else bad "Ursache weg: läuft nicht"; fi
    ;;
karte)
    # Kleines Dateisystem, das wirklich voll läuft.
    if command -v hdiutil >/dev/null; then
        hdiutil create -quiet -size 8m -fs HFS+ -volname einktest "$W/karte.dmg"
        DISK=$W/mnt
        mkdir "$DISK"
        hdiutil attach -quiet -nobrowse -mountpoint "$DISK" "$W/karte.dmg"
        EINK_TEST_ROOT=$DISK/root
        frame
        publish 1.1.0 gut
        update 1.0.0
        check "zu wenig Platz: abgelehnt, bevor etwas geladen wird" '[ $rc = 1 ] && [[ $msg == *Platz* ]] && [ ! -e "$R/pending" ]'
        # Erst nach dem Einspielen voll: umgeschaltet, aber nicht mehr schreibbar.
        place "$R/versions/1.1.0" 1.1.0 absturz
        # Echte Programme sind einige MB groß; ihr Platz hilft beim Rückfall.
        head -c 1000000 /dev/zero | tr "\0" "#" >>"$R/versions/1.1.0/eink"
        ln -sfn versions/1.0.0 "$R/previous"
        echo 1.1.0 >"$R/pending"
        ln -sfn versions/1.1.0 "$R/current"
        dd if=/dev/zero of="$DISK/voll" bs=4k 2>/dev/null
        dd if=/dev/zero of="$DISK/voll2" bs=1 count=4096 2>/dev/null
        power_on
        endet_mit 1.0.0 "Karte läuft in der Probe voll"
        power_cut
        unset EINK_TEST_ROOT
    else
        todo "volle Karte: braucht hdiutil"
    fi
    # Datenordner nicht beschreibbar: ohne Sicherung kein Versuch.
    frame
    publish 1.1.0 wandelt-absturz 2
    update 1.0.0
    chmod 555 "$D"
    power_on
    endet_mit 1.0.0 "Daten lassen sich nicht sichern"
    check "gilt nicht als gescheitert" '! grep -qx 1.1.0 "$R/failed" 2>/dev/null'
    chmod 755 "$D"
    # Verfaulte Karte: Programmdatei der laufenden Version ist Müll.
    frame
    publish 1.1.0 gut
    power_on
    settled 1.0.0
    update 1.0.0
    restart
    settled 1.1.0
    head -c 4096 /dev/urandom >"$W/muell"
    mv "$W/muell" "$R/versions/1.1.0/eink"
    chmod 755 "$R/versions/1.1.0/eink"
    restart
    endet_mit 1.0.0 "Programmdatei verfault"
    # Alles unter versions/ weg.
    power_cut
    rm -rf "${R:?}/versions/1.0.0" "${R:?}/versions/1.1.0"
    power_on
    endet_mit 0.9.0 "alle Versionen verschwunden"
    publish 1.2.0 gut
    update 0.9.0
    if [ $rc = 0 ]; then
        restart
        endet_mit 1.2.0 "Reparatur ohne gültiges current"
    else
        todo "Reparatur ohne gültiges current (eink-device: $msg)"
    fi
    ;;
rettung)
    frame
    power_on
    settled 1.0.0
    # Die Grundversion ruft hier den echten Updater.
    printf '#!/bin/sh\n[ "$1" = update ] && T_HAND=1 exec "%s" "%s" 0.9.0\n' "$UPDATER" "$R" >"$W/base/eink"
    publish 1.1.0 gut
    rescue() { EINK_ROOT=$R EINK_BASE=$W/base/eink EINK_DATA_DIR=$D "$SH" "$HERE/../eink-rescue" 2>/dev/null; }
    touch "$R/checked"
    rescue
    check "Suche läuft normal: Rettung hält sich raus" '[ ! -e "$R/pending" ]'
    touch -t 202001010000 "$R/checked"
    printf '{\n  "auto_update": false\n}' >"$D/eink.json"
    rescue
    check "Automatik abgeschaltet: Rettung hält sich raus" '[ ! -e "$R/pending" ]'
    rm -f "${D:?}/eink.json"
    rescue
    restart
    endet_mit 1.1.0 "Updater der laufenden Version kaputt"
    # Rückgezogenes Release: Auf dem Server steht etwas Älteres als installiert.
    publish 1.0.5 gut
    rescue
    if [ -e "$R/pending" ]; then
        todo "Rettung stuft auf 1.0.5 zurück (eink-device: Untergrenze fehlt)"
    else
        ok "Rettung stuft nicht zurück"
    fi
    # Panelbild läuft, während der Dienst für das Update endet.
    frame bild
    power_on
    settled 1.0.0
    publish 1.1.0 gut
    update 1.0.0
    restart
    endet_mit 1.1.0 "Update während eines Panelbilds"
    check "Bild wurde fertig" 'grep -q fertig "$W/bild"'
    frame
    publish 1.1.0 bild
    update 1.0.0
    power_on
    endet_mit 1.0.0 "Rückfall während eines Panelbilds"
    check "Bild wurde fertig" 'grep -q fertig "$W/bild"'
    ;;
kette)
    frame
    power_on
    settled 1.0.0
    publish 1.1.0 gut
    update 1.0.0
    check "alt -> neu installiert" '[ $rc = 0 ]'
    restart
    endet_mit 1.1.0 "erstes Update"
    publish 1.2.0 gut
    update 1.1.0
    check "neu -> übernächste installiert" '[ $rc = 0 ]'
    restart
    endet_mit 1.2.0 "zweites Update"
    publish 1.3.0 absturz
    update 1.2.0
    restart
    endet_mit 1.2.0 "kaputte Fassung"
    check "kaputte Fassung gesperrt" 'grep -qx 1.3.0 "$R/failed"'
    update 1.2.0
    check "kaputte Fassung kommt nicht wieder" '[ $rc = 3 ]'
    # Updateadresse tot (nichts lauscht dort), nur die Ersatzadresse hat die nächste.
    rm -rf "${W:?}/www/u" "${R:?}/update-state.json"
    addresses "http://127.0.0.1:9/u" "http://127.0.0.1:$PORT/m"
    publish 1.4.0 gut
    mv "$W/www/u" "$W/www/m"
    T_PUBLIC=http://127.0.0.1:9/u
    T_HAND=1 update 1.2.0
    check "nur über die Ersatzadresse installiert" '[ $rc = 0 ]'
    restart
    endet_mit 1.4.0 "Update nur über die Ersatzadresse"
    ;;
*)
    echo "unbekannter Teil: $1 ($PARTS)"
    exit 2
    ;;
esac
echo "== $1: $fails Fehler, $open offen, $(($(date +%s) - begin)) s"
[ "$fails" -eq 0 ]
