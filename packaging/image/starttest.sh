#!/bin/bash
# Startet ein Image in QEMU als Raspberry Pi 3B und wartet, bis das Programm
# über das Netz antwortet. Nur für Linux mit qemu-system-arm, mtools und curl.
#
#   starttest.sh bilderrahmen-2.1.0.img
#
# Ersetzt keinen Test am Gerät: QEMU hat weder WLAN noch SPI-Display, und
# hängt das Programm am Netzkabel-Ersatz, überspringt es den Hotspot.
set -euo pipefail
image=$(realpath "${1:?Image fehlt}")
limit=${EINK_START_S:-1200}
port=${EINK_START_PORT:-5081}
work=$(mktemp -d)
pid=
trap '[ -z "$pid" ] || kill "$pid" 2>/dev/null || true; rm -rf "${work:?}"' EXIT

for f in kernel8.img bcm2710-rpi-3-b.dtb initramfs8 cmdline.txt; do
    mcopy -i "$image@@8M" "::$f" "$work/"
done
# QEMU verlangt eine Kartengröße, die eine Zweierpotenz ist. Das Image bleibt
# unverändert; auf der größeren Karte zeigt sich auch das Vergrößern.
cp --sparse=always "$image" "$work/karte.img"
truncate -s 8G "$work/karte.img"
line="$(sed 's/ quiet / /' "$work/cmdline.txt") console=ttyAMA0,115200 console=ttyAMA1,115200 systemd.show_status=1"
qemu-system-aarch64 -M raspi3b -kernel "$work/kernel8.img" -dtb "$work/bcm2710-rpi-3-b.dtb" \
    -initrd "$work/initramfs8" -append "$line" -drive "file=$work/karte.img,format=raw,if=sd" \
    -netdev "user,id=n,hostfwd=tcp:127.0.0.1:$port-:80" -device usb-net,netdev=n \
    -display none -monitor none -serial "file:$work/seriell.txt" -no-reboot &
pid=$!

end=$((SECONDS + limit))
until curl -sf -m 5 "http://127.0.0.1:$port/health" >/dev/null; do
    if [ $SECONDS -ge $end ] || ! kill -0 "$pid" 2>/dev/null; then
        echo "Keine Antwort nach $SECONDS s. Letzte Zeilen der Konsole:" >&2
        tail -n 80 "$work/seriell.txt" >&2
        exit 1
    fi
    sleep 5
done
echo "Programm antwortet nach $SECONDS s"
if grep -E 'Kernel panic|emergency mode|Dependency failed|Failed to start' "$work/seriell.txt"; then
    echo "Fehler beim Start" >&2
    exit 1
fi
