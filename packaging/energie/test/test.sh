#!/bin/sh
# Prüft eink-energie ohne Pi: Wurzelordner und systemctl sind Attrappen. Der
# Ordner dafür bleibt unter $TMPDIR liegen, das System räumt ihn auf.
set -u
here=$(cd "$(dirname "$0")" && pwd)
sh=${SHELL_UNTER_TEST:-sh}
tmp=$(mktemp -d) || exit 1
r=$tmp/root bad=0 n=0
ok() { n=$((n + 1)); if eval "$2"; then echo "gut     $1"; else echo "FEHLER  $1"; bad=$((bad + 1)); fi; }

mkdir -p "$r/proc/sys/vm" "$r/proc/sys/kernel" "$r/proc/device-tree" "$r/proc/42" "$r/sys/class/net/wlan0/wireless" \
    "$r/sys/class/net/wt0" "$r/sys/class/leds/ACT" "$r/sys/devices/system/cpu/cpu0/cpufreq" "$r/boot/firmware" "$r/dev"
echo 500 >"$r/proc/sys/vm/dirty_writeback_centisecs"
echo 3000 >"$r/proc/sys/vm/dirty_expire_centisecs"
echo 6.12 >"$r/proc/sys/kernel/osrelease"
printf 'Raspberry Pi Zero W Rev 1.1\0' >"$r/proc/device-tree/model"
echo "3600.5 3000.0" >"$r/proc/uptime"
printf 'cpu  9000 0 9000 342000 0 0 0 0 0 0\ncpu0 9000 0 9000 342000 0 0 0 0 0 0\nintr 450000 1 2\nctxt 673200\n' >"$r/proc/stat"
echo "42 (net bird) S 1 1 1 0 -1 0 0 0 0 0 8000 700 0 0" >"$r/proc/42/stat"
echo "none [mmc0] default-on" >"$r/sys/class/leds/ACT/trigger"
echo ondemand >"$r/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor"
echo "dtoverlay=vc4-kms-v3d=off" >"$r/boot/firmware/config.txt"
printf 'Filename Type\n/var/swap file\n' >"$r/proc/swaps"
cat >"$tmp/systemctl" <<'S'
#!/bin/sh
echo "$*" >>"$LOG"
f=$UNITSTATE
case $1 in
is-enabled) grep -qxF "$2" "$f" && echo enabled || { echo disabled; exit 1; } ;;
disable) grep -vxF "$3" "$f" >"$f.n"; mv "$f.n" "$f" ;;
enable) echo "$3" >>"$f" ;;
esac
S
chmod +x "$tmp/systemctl"
export LOG=$tmp/log UNITSTATE=$tmp/units EINK_ROOT_DIR=$r EINK_SYSTEMCTL=$tmp/systemctl
: >"$LOG"
printf 'ModemManager.service\nman-db.timer\n' >"$UNITSTATE"
cp "$UNITSTATE" "$tmp/units.vorher"
e() { "$sh" "$here/../eink-energie" "$@"; }

find "$r" -type f | sort | xargs cksum >"$tmp/vorher"
out=$(e)
find "$r" -type f | sort | xargs cksum >"$tmp/nachher"
ok "zeigen ändert nichts" 'cmp -s "$tmp/vorher" "$tmp/nachher"'
ok "Rechenzeit 5 %" 'echo "$out" | grep -q "Rechenzeit *5.0 %"'
ok "Kontextwechsel je s" 'echo "$out" | grep -q "Kontextwechsel *187 je s"'
ok "falsche vc4-Zeile fällt auf" 'echo "$out" | grep -q "^anders *config.txt"'
ok "Lampe fällt auf" 'echo "$out" | grep -q "^anders *Lampe ACT *mmc0"'
ok "Auslagern auf der Karte fällt auf" 'echo "$out" | grep -q "^anders *Auslagern"'
ok "Fernzugriff wird genannt" 'echo "$out" | grep -q "wt0 ist an"'
ok "Programm mit Leerzeichen im Namen" 'echo "$out" | grep -q "87  net_bird"'
ok "Taktregler gut" 'echo "$out" | grep -q "^gut *Taktregler *ondemand"'

e anwenden >/dev/null; rc=$?
ok "anwenden gelingt" '[ $rc = 0 ]'
ok "Dateien liegen da" '[ -f "$r/etc/sysctl.d/90-eink-energie.conf" ] && [ -f "$r/etc/NetworkManager/conf.d/90-eink-energie.conf" ]'
ok "Dienste sind aus" '[ ! -s "$UNITSTATE" ]'
echo 6000 >"$r/proc/sys/vm/dirty_writeback_centisecs"
e anwenden >/dev/null
ok "zweimal anwenden behält die alten Werte" 'grep -qx vm.dirty_writeback_centisecs=500 "$r/var/lib/eink-energie/karte"'
ok "zweimal anwenden behält die Dienste" '[ "$(wc -l <"$r/var/lib/eink-energie/dienste")" -eq 2 ]'
e zurueck wlan >/dev/null
ok "einzeln zurück" '[ ! -e "$r/etc/NetworkManager/conf.d/90-eink-energie.conf" ] && [ -f "$r/etc/sysctl.d/90-eink-energie.conf" ]'
e zurueck >/dev/null
ok "alles zurück" '[ ! -e "$r/etc/sysctl.d/90-eink-energie.conf" ] && [ "$(sort "$UNITSTATE")" = "$(sort "$tmp/units.vorher")" ]'
ok "nichts Neues eingeschaltet" '! grep -q "enable --now trigger" "$LOG"'
ok "nie SSH, Zeit, mDNS, WLAN angehalten" '! grep -Eq "(disable|stop|restart).*(ssh|timesync|avahi|NetworkManager|wpa)" "$LOG"'
e anwenden quatsch >/dev/null 2>&1; rc=$?
ok "Unbekanntes ändert nichts" '[ $rc = 2 ]'
echo "$n Prüfungen, $bad Fehler"
[ "$bad" = 0 ]
