#!/bin/sh
# Prüft eink-fernzugriff mit nachgebauten Programmen in einem Wegwerfordner.
set -u
here=$(cd "$(dirname "$0")/.." && pwd)
SH=${EINK_TEST_SH:-/bin/sh}
base=$(mktemp -d "${TMPDIR:-/tmp}/eink-fern.XXXXXX") || exit 1
trap 'rm -rf "${base:?}/"' EXIT
n=0
bad=0
check() { n=$((n + 1)); if eval "$2"; then :; else bad=$((bad + 1)); echo "FEHLER $T: $1"; fi; }

fresh() {
    T=$1
    r=$base/$n-$T
    mkdir -p "$r/bin" "$r/run/eink/fernzugriff" "$r/var/lib/eink" "$r/etc/apt" "$r/state" "$r/usr/lib/eink/fernzugriff"
    chmod 700 "$r/run/eink"
    cp -R "$here/schluessel" "$r/usr/lib/eink/fernzugriff/"
    echo 'VERSION_CODENAME=bookworm' >"$r/etc/os-release"
    echo 'nameserver 192.168.1.1' >"$r/etc/resolv.conf"
    echo 'default via 192.168.1.1 dev wlan0 metric 600' >"$r/state/route"
    # Jedes Programm schreibt mit, wie es aufgerufen wurde.
    for c in apt-get dpkg systemctl ip ping nmcli iptables sync df; do
        cat >"$r/bin/$c" <<'S'
#!/bin/sh
s=$(dirname "$0")/../state
c=$(basename "$0")
echo "$c $*" >>"$s/log"
case "$c $*" in
"apt-get update"*) [ ! -f "$s/apt-fehler" ] || { cat "$s/apt-fehler"; exit 100; } ;;
"apt-get install"*)
    [ ! -f "$s/install-fehler" ] || { cat "$s/install-fehler"; exit 100; }
    for p in "$@"; do :; done
    cp "$s/../vpn" "$s/../bin/$p" ;;
"apt-get purge"*) for p in "$@"; do :; done; case $p in netbird | tailscale) rm -f "$(dirname "$0")/$p" ;; esac ;;
"dpkg --print-architecture") echo armhf ;;
"df "*) printf 'K\nx 1 1 %s 1 /\n' "$(cat "$s/frei" 2>/dev/null || echo 9000000)" ;;
"ip -4 route show"*) cat "$s/route" ;;
"ip -4 route get"*) sed 's/default/9.9.9.9/; s/ metric.*/ src 192.168.1.5 uid 0/' "$s/route" ;;
"ip -4 -o addr"*) cat "$s/adressen" 2>/dev/null || echo '2: wlan0    inet 192.168.1.5/24' ;;
"ping "*) [ ! -f "$s/stumm" ] ;;
"nmcli connection import"*)
    for p in "$@"; do :; done
    cp "$p" "$s/wg"; [ ! -f "$s/import-fehler" ] ;;
"nmcli -g connection.type"*) [ -f "$s/wg" ] ;;
"nmcli connection delete"*) rm -f "$s/wg" ;;
"nmcli -g GENERAL.STATE"*) echo activated ;;
"nmcli -g ipv4.addresses"*) echo 10.8.0.2/24 ;;
esac
S
        chmod +x "$r/bin/$c"
    done
    cat >"$r/vpn" <<'S'
#!/bin/sh
s=$(dirname "$0")/../state
c=$(basename "$0")
echo "$c $*" >>"$s/log"
case $1 in
status) echo Hinweis; printf '{\n  "netbirdIp": "100.90.1.2/16"\n}\n' ;;
up)
    for a in "$@"; do
        case $a in
        file:*) cp "${a#file:}" "$s/schluessel" ;;
        */schluessel) cp "$a" "$s/schluessel" ;;
        esac
    done
    [ ! -f "$s/up-text" ] || cat "$s/up-text"
    [ ! -f "$s/up-tut" ] || . "$s/up-tut"
    exit "$(cat "$s/up-ende" 2>/dev/null || echo 0)" ;;
esac
S
    chmod +x "$r/vpn"
}
ask() { printf '%s\n' "$@" >"$r/run/eink/fernzugriff/auftrag"; }
run() { PATH="$r/bin:/usr/bin:/bin:/usr/sbin:/sbin" EINK_FERN_ROOT=$r EINK_FERN_TICK=0.02 "$SH" "$here/eink-fernzugriff" "$@" >"$r/out" 2>&1; rc=$?; }
get() { sed -n "s/^$1=//p" "$r/run/eink-fernzugriff/job" 2>/dev/null; }
log() { grep -q -e "$1" "$r/state/log" 2>/dev/null; }
code() { [ "$rc" -ne 0 ] && [ "$(get code)" = "$1" ]; }
tidy() { [ ! -e "$r/run/eink-fernzugriff/geheim" ] && [ ! -e "$r/run/eink/fernzugriff/auftrag" ]; }
SECRET=ABCDEF12-3456-7890-ABCD-EF1234567890

fresh auftraege
for a in '' x 'netbird-install; reboot' ../status 'wireguard-install' 'status status' "netbird-up"; do
    run "$a"
    check "abgelehnt: $a" '[ $rc -eq 2 ]'
done
check 'nichts aufgerufen' '[ ! -e "$r/state/log" ]'

for p in netbird tailscale; do
    fresh "installieren-$p"
    run $p-install
    check erfolg '[ $rc -eq 0 ] && [ "$(get ergebnis)" = ok ]'
    check quelle 'grep -q "^Signed-By: /etc/apt/keyrings/eink-$p" "$r/etc/apt/sources.list.d/eink-$p.sources" && ! grep -qi trusted "$r/etc/apt/sources.list.d/eink-$p.sources"'
    check 'Quelle liefert nur ein Paket' 'grep -q "Pin-Priority: -1" "$r/etc/apt/preferences.d/eink-$p"'
    check schluessel 'cmp -s "$r/etc/apt/keyrings/"eink-$p.* "$here/schluessel/"$p.*'
    check 'kein curl' '! log "curl\|wget"'
    ask "key=$SECRET" name=kueche server=https://vpn.example.org:8443/x
    run $p-connect
    check verbunden '[ $rc -eq 0 ]'
    check 'Schlüssel kam an' '[ "$(cat "$r/state/schluessel")" = $SECRET ]'
    check 'Schlüssel nirgends sichtbar' '! grep -rq $SECRET "$r/state/log" "$r/out" "$r/run" "$r/var" "$r/etc"'
    check aufgeraeumt tidy
    check 'kein fremder Namensdienst, keine Wege' 'log "disable-dns.*disable-client-routes\|accept-dns=false --accept-routes=false"'
    check server 'log "https://vpn.example.org:8443/x"'
    check 'Probe beendet' '[ ! -e "$r/var/lib/eink-fernzugriff/probe" ]'
    : >"$r/state/log"
    run $p-disconnect
    check getrennt '[ $rc -eq 0 ] && log "systemctl disable --now $p"'
    run $p-connect
    check 'Server gemerkt' '[ $rc -eq 0 ] && log "https://vpn.example.org:8443/x"'
    mkdir -p "$r/var/lib/$p"
    run $p-remove
    check entfernt '[ $rc -eq 0 ] && [ ! -e "$r/bin/$p" ] && [ ! -e "$r/var/lib/$p" ] && [ ! -e "$r/var/lib/eink-fernzugriff/$p" ] && [ -z "$(find "$r/etc/apt" -type f)" ]'
done

while IFS='|' read -r text want; do
    fresh "quelle-$want"
    echo "$text" >"$r/state/apt-fehler"
    run netbird-install
    check "$want" 'code $want && [ -z "$(find "$r/etc/apt" -type f)" ] && [ ! -e "$r/var/lib/eink-fernzugriff/netbird" ] && ! log "apt-get install"'
done <<'L'
E: Could not resolve host|no_internet
E: The repository is not signed. NO_PUBKEY 83F79AD029778355|signature
E: Release file is not valid yet|clock
L
fresh abbruch
echo 'dpkg: error processing' >"$r/state/install-fehler"
run netbird-install
check zurueckgenommen 'code install_failed && log "apt-get purge.* netbird" && [ -z "$(find "$r/etc/apt" -type f)" ]'
fresh platz
echo 100000 >"$r/state/frei"
run tailscale-install
check 'wenig Platz' 'code space && ! log apt-get'
fresh altes-system
echo 'VERSION_CODENAME=buster' >"$r/etc/os-release"
run tailscale-install
check unbekannt 'code unsupported'

fresh vorhanden
cp "$r/vpn" "$r/bin/netbird"
for a in install connect disconnect remove; do
    run netbird-$a
    check "fremd bleibt: $a" 'code foreign'
done
run tailscale-install
check 'kein zweites daneben' 'code other'
check unveraendert '! log "netbird \|systemctl\|apt-get"'
run status
check erkannt 'grep -qx netbird=fremd "$r/run/eink-fernzugriff/status" && head -n 1 "$r/run/eink-fernzugriff/netbird.json" | grep -qx "{"'
check 'nur gelesen' '! log "netbird \(up\|down\|logout\)"'

own() { fresh "$1"; cp "$r/vpn" "$r/bin/$2"; mkdir -p "$r/var/lib/eink-fernzugriff"; : >"$r/var/lib/eink-fernzugriff/$2"; }
while IFS='|' read -r text want; do
    own "schluessel-$want" netbird
    echo "$text" >"$r/state/up-text"
    echo 1 >"$r/state/up-ende"
    ask "key=$SECRET"
    run netbird-connect
    check "$want" 'code $want && log "systemctl disable --now netbird" && tidy'
done <<'L'
Error: login failed: rpc error: code = PermissionDenied desc = setup key is invalid|bad_key
Error: setup key is expired|key_expired
Error: dial tcp: lookup api.netbird.io: i/o timeout|no_answer
L
own link tailscale
printf 'dial https://fremd.example/x\nTo authenticate, visit:\n\n\thttps://login.tailscale.com/a/1234abcd\n' >"$r/state/up-text"
echo 'sleep 1; cp "$s/../run/eink-fernzugriff/job" "$s/job-dabei"' >"$r/state/up-tut"
run tailscale-connect
check 'Link durchgereicht' '[ $rc -eq 0 ] && grep -qx "url=https://login.tailscale.com/a/1234abcd" "$r/state/job-dabei" && grep -qx phase=anmelden "$r/state/job-dabei"'
check 'Link danach weg' '[ -z "$(get url)" ]'
own link-abgelaufen netbird
printf 'Use this URL to log in:\n\nhttps://login.netbird.io/activate?user_code=AB-CD\n' >"$r/state/up-text"
echo 'exec sleep 100' >"$r/state/up-tut"
run netbird-connect
check 'Anmeldung verfallen' 'code login_timeout'

own weg-weg netbird
echo 'echo "default dev wt0" >"$s/route"' >"$r/state/up-tut"
run netbird-connect
check 'Standardroute übernommen: getrennt' 'code network && log "netbird down" && log "systemctl disable --now netbird"'
own dns-weg tailscale
echo 'echo "nameserver 100.100.100.100" >"$s/../etc/resolv.conf"' >"$r/state/up-tut"
run tailscale-connect
check 'Namensdienst übernommen: getrennt' 'code network && log "tailscale down"'
own router-weg netbird
echo ': >"$s/stumm"' >"$r/state/up-tut"
run netbird-connect
check 'Router weg: getrennt' 'code network'
own gleiches-netz netbird
echo '2: wlan0    inet 100.70.0.5/24' >"$r/state/adressen"
run netbird-connect
check 'Heimnetz wie VPN' 'code clash && ! log "netbird up"'
own stromausfall netbird
echo netbird >"$r/var/lib/eink-fernzugriff/probe"
run pruefen
check 'ungeprüft getrennt' 'code interrupted && log "systemctl disable --now netbird" && [ ! -e "$r/var/lib/eink-fernzugriff/probe" ]'
own zuruecksetzen tailscale
mkdir -p "$r/var/lib/tailscale"
echo '{}' >"$r/var/lib/eink/zuruecksetzen.json"
run pruefen
check 'mit gelöscht' '[ ! -e "$r/bin/tailscale" ] && [ ! -e "$r/var/lib/tailscale" ] && ! log "tailscale logout"'

own angaben netbird
for x in 'server=http://vpn.example.org' 'server=https://a b' 'server=https://a.de/$(reboot)' 'server=--help' \
    'server=https://a.de;id' 'name=a;b' 'name=-x' 'name=$(id)' 'key=kurz' 'key=--management-url=https://x' 'key=abcdefgh ij' 'key=`touch /x`12345'; do
    ask "$x"
    run netbird-connect
    check "abgelehnt: $x" '[ $rc -eq 1 ] && ! log "netbird up" && tidy'
done
ln -s /etc/passwd "$r/run/eink/fernzugriff/auftrag"
run netbird-connect
check 'Verweis wird nicht gelesen' '! grep -rq root: "$r/run" "$r/state/log" && [ -s /etc/passwd ]'

K=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=
wg() { ask 'wg=[Interface]' "wg=PrivateKey = $K" 'wg=Address = 10.8.0.2/24' 'wg=[Peer]' "wg=PublicKey = $K" "wg=$1" 'wg=Endpoint = vpn.example.org:51820' "${2:-wg=PersistentKeepalive = 25}"; }
fresh wireguard
wg 'AllowedIPs = 10.8.0.0/24'
run wireguard-connect
check verbunden '[ $rc -eq 0 ] && grep -qx "AllowedIPs = 10.8.0.0/24" "$r/state/wg"'
check 'keine Standardroute' 'log "ipv4.never-default yes ipv6.never-default yes ipv4.ignore-auto-dns yes"'
check 'Schlüssel nirgends sichtbar' '! grep -rq $K "$r/state/log" "$r/out" "$r/run" "$r/var"'
run status
check status 'grep -qx wireguard=eigen "$r/run/eink-fernzugriff/status" && grep -qx "wireguard_adresse=10.8.0.2/24" "$r/run/eink-fernzugriff/status"'
run wireguard-disconnect
run wireguard-connect
check 'ohne Datei wieder an' '[ $rc -eq 0 ]'
run wireguard-remove
check entfernt '[ $rc -eq 0 ] && [ ! -e "$r/state/wg" ]'
for x in 'AllowedIPs = 0.0.0.0/0' 'AllowedIPs = 10.0.0.0/8, ::/0' 'PostUp = reboot' 'AllowedIPs = 10.8.0.0/24; id'; do
    fresh wg-schlecht
    wg "$x"
    run wireguard-connect
    check "abgelehnt: $x" 'code bad_config && ! log "nmcli connection import"'
done
fresh wg-fremd
: >"$r/state/wg"
wg 'AllowedIPs = 10.8.0.0/24'
run wireguard-connect
check 'fremde Verbindung bleibt' 'code foreign && [ -e "$r/state/wg" ] && ! log delete'

if command -v gpg >/dev/null; then
    T=schluessel
    G=$(mktemp -d "$base/gpg.XXXX")
    chmod 700 "$G"
    fp() { GNUPGHOME=$G gpg --show-keys --with-colons "$1" 2>/dev/null | awk -F: '$1 == "fpr" { print $10; exit }'; }
    check netbird '[ "$(fp "$here/schluessel/netbird.asc")" = EFE37DF047DF7CCDF1FC54FA83F79AD029778355 ]'
    check tailscale '[ "$(fp "$here/schluessel/tailscale.gpg")" = 2596A99EAAB33821893C0A79458CA832957F5868 ]'
fi
echo "$n Prüfungen, $bad Fehler"
[ "$bad" -eq 0 ]
