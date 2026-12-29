#!/bin/bash
# Gerät: alt -> neu -> übernächste gegen beliebige Adressen, danach Rückfall bei
# kaputter Fassung und Update nur über die Ersatzadresse.
#
#   update-chain.sh local
#       alles auf diesem Rechner (fehlertest.sh, Teil „kette“).
#   update-chain.sh packages <ordner> <version> …
#       Testpakete für `mysvc release` bauen: je Version eink-<version>.tar.gz,
#       eine Version mit „!“ am Ende stürzt ab.
#   update-chain.sh remote --updates <url,…> --mirrors <url,…> --keys <hex,…> \
#       --from <laufende Version> --expect <version,…> [--app eink]
#       [--component device] [--arch x86_64] [--channel stable] [--mirror-only]
#       Spielt nacheinander genau die erwarteten Versionen ein. Vor jedem Schritt
#       muss die nächste in der Zentrale freigegeben sein (Enter wartet darauf).
#
# `local` und `remote` brauchen den gebauten Testupdater in EINK_TESTUPDATER.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
die() { echo "Fehler: $*" >&2; exit 1; }

case ${1:-} in
local)
    exec "$here/fehlertest.sh" kette
    ;;
packages)
    out=${2:?Ordner fehlt}
    shift 2
    mkdir -p "$out"
    work=$(mktemp -d "${TMPDIR:-/tmp}/eink-chain.XXXXXX")
    trap 'rm -rf "${work:?}"' EXIT
    for v in "$@"; do
        run='echo '"${v%!}"' >"$EINK_ROOT/healthy"; trap "exit 0" TERM; while :; do sleep 1; done'
        [ "$v" = "${v%!}" ] || run='exit 101'
        v=${v%!}
        printf '#!/bin/sh\nif [ "$1" = --version ]; then echo "eink %s"; exit 0; fi\n%s\n' "$v" "$run" >"$work/eink"
        chmod 755 "$work/eink"
        python3 "$here/../release/pack.py" "$work/eink" "$out/eink-$v.tar.gz"
    done
    ;;
remote)
    shift
    from= expect= app=eink component=device arch=x86_64 channel=stable updates= mirrors= keys= mirror_only=
    while [ $# -gt 0 ]; do
        case $1 in
        --updates) updates=$2 ;;
        --mirrors) mirrors=$2 ;;
        --keys) keys=$2 ;;
        --from) from=$2 ;;
        --expect) expect=$2 ;;
        --app) app=$2 ;;
        --component) component=$2 ;;
        --arch) arch=$2 ;;
        --channel) channel=$2 ;;
        --mirror-only) mirror_only=1; shift; continue ;;
        *) die "unbekannt: $1" ;;
        esac
        shift 2
    done
    [ -n "$updates" ] && [ -n "$keys" ] && [ -n "$from" ] && [ -n "$expect" ] || die "Angaben fehlen, siehe Kopf"
    updater=${EINK_TESTUPDATER:?Pfad zum gebauten testupdater}
    work=$(mktemp -d "${TMPDIR:-/tmp}/eink-chain.XXXXXX")
    trap 'rm -rf "${work:?}"' EXIT
    root=$work/root
    mkdir -p "$root/versions/$from"
    printf '#!/bin/sh\n' >"$root/versions/$from/eink"
    chmod 755 "$root/versions/$from/eink"
    ln -s "versions/$from" "$root/current"
    # Nur Ersatzadresse: eine Updateadresse, an der nichts lauscht.
    [ -z "$mirror_only" ] || updates=https://127.0.0.1:9
    export T_UPDATES=$updates T_MIRRORS=$mirrors T_KEYS=$keys T_APP=$app T_COMPONENT=$component \
        T_ARCH=$arch T_CHANNEL=$channel T_HAND=1
    case $updates$mirrors in *http://*) export T_HTTP=1 ;; esac
    current=$from
    for v in ${expect//,/ }; do
        [ -z "${EINK_CHAIN_PAUSE:-}" ] || read -r -p "$v freigegeben? Enter " _
        "$updater" "$root" "$current" || die "$v: nicht installiert (Ende $?)"
        [ "$(readlink "$root/current")" = "versions/$v" ] || die "erwartet $v, da ist $(readlink "$root/current")"
        # Was eink-launch nach bestandener Probe tut.
        EINK_ROOT=$root EINK_BASE=$work/none EINK_PROBATION_S=10 RUNTIME_DIRECTORY=$work/run \
            /bin/sh "$here/../eink-launch" serve >/dev/null 2>&1 &
        launch=$!
        for _ in $(seq 1 30); do [ -e "$root/pending" ] || break; sleep 1; done
        kill "$launch" 2>/dev/null || true
        wait "$launch" 2>/dev/null || true
        [ ! -e "$root/pending" ] || die "$v: Probe nicht bestanden"
        if [ "$(readlink "$root/current")" = "versions/$v" ]; then
            echo "ok: $current -> $v"
            current=$v
        else
            echo "ok: $v fehlerhaft, zurück auf $current"
        fi
    done
    ;;
*)
    sed -n '2,18p' "$0"
    exit 2
    ;;
esac
