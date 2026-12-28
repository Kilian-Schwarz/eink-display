#!/bin/sh
# Prüft eink-grow ohne Pi an einer nachgebauten Karte. Aufruf: sh grow-test.sh
set -u
here=$(cd "$(dirname "$0")" && pwd)
t=$(mktemp -d)
trap 'rm -rf "${t:?}"' EXIT
bad=0
ok() { if [ "$2" = "$3" ]; then echo "  gut     $1"; else echo "  FEHLER  $1: $2 statt $3"; bad=$((bad + 1)); fi; }

START=1064960 OLD=2000000
card() { # Sektoren der Karte, Partitionstyp, Byte im dritten Eintrag
    mkdir -p "$t/sys/dev/block" "$t/sys/devices/mmcblk0/mmcblk0p2" "$t/dev"
    p=$t/sys/devices/mmcblk0
    echo "$1" >"$p/size"; echo 2 >"$p/mmcblk0p2/partition"
    echo $START >"$p/mmcblk0p2/start"; echo $OLD >"$p/mmcblk0p2/size"
    ln -sfn ../../devices/mmcblk0/mmcblk0p2 "$t/sys/dev/block/179:2"
    python3 - "$t/dev/mmcblk0" $START $OLD "$2" "$3" <<'PY'
import struct, sys
path, start, size, kind, third = sys.argv[1], *map(int, sys.argv[2:])
b = bytearray(i * 7 % 251 for i in range(4096))
b[446:512] = bytes(64) + b"\x55\xaa"
b[446 + 4] = 12
b[462 + 4] = kind
struct.pack_into("<II", b, 462 + 8, start, size)
b[478 + 4] = third
open(path, "wb").write(b)
PY
    cp "$t/dev/mmcblk0" "$t/vorher"
}
run() { # Ergebnis von partx
    printf '#!/bin/sh\necho "partx $*" >>"%s/ruf"\nexit %s\n' "$t" "$1" >"$t/partx"
    printf '#!/bin/sh\necho "growfs $*" >>"%s/ruf"\n' "$t" >"$t/growfs"
    chmod 755 "$t/partx" "$t/growfs"; : >"$t/ruf"
    EINK_SYS=$t/sys EINK_DEV=$t/dev EINK_PARTX=$t/partx EINK_GROWFS=$t/growfs EINK_ROOTDEV='179:2  ' \
        "${TESTSH:-sh}" "$here/root/usr/lib/eink/eink-grow" 2>"$t/log"
}
size() { python3 -c "import struct;print(struct.unpack_from('<I',open('$t/dev/mmcblk0','rb').read(),474)[0])"; }
others() { python3 -c "
a,b=(open('$t/'+n,'rb').read() for n in ('vorher','dev/mmcblk0'))
print(len(a)==len(b) and a[:474]+a[478:]==b[:474]+b[478:])"; }
calls() { sed "s|$t||" "$t/ruf" | tr '\n' ';'; }
ALL="partx -u --nr 2 /dev/mmcblk0;growfs /;"

for cards in 15523840 62333952 249737216; do
    card $cards 131 0; run 0
    ok "Karte $cards: Länge" "$(size)" $((cards - START))
    ok "Karte $cards: sonst kein Byte anders" "$(others)" True
    ok "Karte $cards: Kernel, dann Dateisystem" "$(calls)" "$ALL"
done
cp "$t/dev/mmcblk0" "$t/vorher"; run 0
ok "Strom weg nach dem Schreiben: nichts neu, Kernel erfährt es" "$(cmp "$t/vorher" "$t/dev/mmcblk0" && calls)" "$ALL"
echo $((249737216 - START)) >"$t/sys/devices/mmcblk0/mmcblk0p2/size"; run 0
ok "alles gewachsen: nur noch das Dateisystem" "$(calls)" "growfs /;"
card 62333952 131 0; run 1
ok "Kernel lehnt ab: Dateisystem wird trotzdem versucht" "$(calls)" "$ALL"
card 6000000000 131 0; run 0
ok "über 2 TB: Grenze der Partitionstabelle" "$(size)" $((4294967295 - START))
card $((START + OLD)) 131 0; run 0
ok "Karte genau so groß wie das Image" "$(size) $(calls)" "$OLD growfs /;"
card 62333952 12 0; run 0
ok "fremder Partitionstyp bleibt" "$(size) $(calls)" "$OLD growfs /;"
card 62333952 131 131; run 0
ok "dritte Partition bleibt" "$(size) $(calls)" "$OLD growfs /;"
[ $bad = 0 ] || { echo "$bad Fehler"; exit 1; }
echo "alles gut"
