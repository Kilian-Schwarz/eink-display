#!/bin/bash
# Baut eine Veröffentlichung auf dem Mac. Signieren und Hochladen macht
# `mysvc release` (release.toml an der Wurzel des Repos), hier wird nur gebaut.
#
#   release.sh bauen 2.1.0                 Tests, drei Ziele, Prüfungen
#   release.sh paket armv6 2.1.0           ein Ziel nach dist/ (ruft `mysvc release`)
#   release.sh image 2.1.0                 SD-Image nach dist/, nach „paket armv6“
#   release.sh quelle                      öffentliche Schlüssel aus der Konfiguration
#
# EINK_UPDATE_CONFIG: Datei mit Adressen und Schlüsseln (update.conf.example).
# Ergebnis: target/veroeffentlichung/<version>/
# EINK_DOPPELT=1 baut zweimal und vergleicht. EINK_RUN stellt cargo etwas voran.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
rust=$(cd "$here/../.." && pwd)
targets="armv6:arm-unknown-linux-musleabihf aarch64:aarch64-unknown-linux-musl x86_64:x86_64-unknown-linux-musl"

die() { echo "Fehler: $*" >&2; exit 1; }
# Die öffentlichen Schlüssel, die der Bau einsetzt.
config_keys() {
    local f=${EINK_UPDATE_CONFIG:?EINK_UPDATE_CONFIG fehlt: Datei mit Adressen und Schlüsseln}
    sed -n 's/^key *= *\([0-9a-f]\{64\}\) *$/\1/p' "$f"
}
. "$here/example-keys.sh"
version_ok() { [[ $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || die "Version $1 ist unbrauchbar"; }
out() { echo "${EINK_DIST:-$rust/target/veroeffentlichung}/$1"; }
build_into() { # <zielordner von cargo>
    local pair
    export SOURCE_DATE_EPOCH=0 CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=$1
    # Sonst stünden Ordnernamen dieses Rechners im Programm.
    export RUSTFLAGS="--remap-path-prefix=$rust=/eink --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$HOME=/home"
    for pair in $targets; do
        ${EINK_RUN:-} cargo zigbuild --locked --release -j "${EINK_JOBS:-2}" -p eink-app --features betrieb --target "${pair#*:}"
    done
}

case ${1:-} in
quelle)
    config_keys
    ;;
paket)
    z=${2:?Ziel fehlt}
    v=${3:?Version fehlt}
    version_ok "$v"
    cd "$rust"
    [ "$(cat VERSION)" = "$v" ] || die "in rust/VERSION steht eine andere Version als $v"
    export EINK_VERSION=$v
    refuse_example "${EINK_UPDATE_CONFIG:-}"
    keys=$(config_keys)
    [ "$(echo "$keys" | grep -c .)" -ge 2 ] || die "die Konfiguration braucht mindestens zwei Root-Schlüssel"
    case $keys in *000000000000000000000000000000*) die "in der Konfiguration stehen die Platzhalter" ;; esac
    target=
    for pair in $targets; do [ "${pair%%:*}" != "$z" ] || target=${pair#*:}; done
    [ -n "$target" ] || die "unbekanntes Ziel $z"
    base=${CARGO_TARGET_DIR:-$rust/target}
    targets=$z:$target
    build_into "$base"
    mkdir -p dist
    # shellcheck disable=SC2086
    python3 "$here/check_elf.py" "$z" "$base/$target/release/eink" $keys
    python3 "$here/pack.py" "$base/$target/release/eink" "dist/eink-$z.tar.gz"
    ;;
image)
    v=${2:?Version fehlt}
    refuse_example "${EINK_UPDATE_CONFIG:?}"
    version_ok "$v"
    cd "$rust"
    [ "$(cat VERSION)" = "$v" ] || die "in rust/VERSION steht eine andere Version als $v"
    bin=${CARGO_TARGET_DIR:-$rust/target}/arm-unknown-linux-musleabihf/release/eink
    [ -f "$bin" ] || die "erst: release.sh paket armv6 $v"
    mkdir -p dist
    python3 packaging/image/bau.py --programm "$bin" --version "$v" --ziel dist ${EINK_IMAGE_BASIS:+--basis "$EINK_IMAGE_BASIS"}
    mv "dist/bilderrahmen-$v.img.xz" dist/bilderrahmen.img.xz
    # Erst das fertige Image prüfen: Version, eingebaute Schlüssel, Inhalt. Fehler brechen die Veröffentlichung ab.
    python3 packaging/image/pruefen.py "dist/bilderrahmen-$v.img" --programm "$bin" --version "$v" ${EINK_IMAGE_VERBOTEN:+--verboten "$EINK_IMAGE_VERBOTEN"} || { rm -f dist/bilderrahmen.img.xz; die "das Image hat die Prüfung nicht bestanden"; }
    rm -f "dist/bilderrahmen-$v.img"
    ;;
bauen)
    v=${2:?Version fehlt}
    version_ok "$v"
    cd "$rust"
    [ "$(cat VERSION)" = "$v" ] || die "in rust/VERSION steht eine andere Version als $v"
    export EINK_VERSION=$v
    [ -z "$(git status --porcelain -- . 2>/dev/null)" ] || [ "${EINK_UNSAUBER:-0}" = 1 ] || die "es gibt nicht committete Änderungen"
    refuse_example "${EINK_UPDATE_CONFIG:-}"
    keys=$(config_keys)
    [ "$(echo "$keys" | grep -c .)" -ge 2 ] || die "die Konfiguration braucht mindestens zwei Root-Schlüssel"
    case $keys in *000000000000000000000000000000*) die "in der Konfiguration stehen die Platzhalter" ;; esac
    dist=$(out "$v")
    [ ! -e "$dist" ] || die "$dist gibt es schon. Eine Versionsnummer wird nie zweimal vergeben"
    base=${CARGO_TARGET_DIR:-$rust/target}
    ${EINK_RUN:-} cargo test --locked -j "${EINK_JOBS:-2}" --workspace
    ${EINK_RUN:-} cargo build --manifest-path packaging/test/updater/Cargo.toml
    EINK_TESTUPDATER=${CARGO_TARGET_DIR:-$rust/packaging/test/updater/target}/debug/eink-testupdater \
        EINK_STRENG=1 packaging/test/fehlertest.sh
    build_into "$base"
    if [ "${EINK_DOPPELT:-0}" = 1 ]; then
        build_into "$base/zweitbau"
        for pair in $targets; do
            cmp "$base/${pair#*:}/release/eink" "$base/zweitbau/${pair#*:}/release/eink" || die "Bau ist nicht wiederholbar"
        done
        echo "beide Bauläufe bytegleich"
    fi
    mkdir -p "$dist.neu"
    for pair in $targets; do
        z=${pair%%:*}
        bin=$base/${pair#*:}/release/eink
        # shellcheck disable=SC2086
        python3 "$here/check_elf.py" "$z" "$bin" $keys
        python3 "$here/pack.py" "$bin" "$dist.neu/eink-$z.tar.gz"
    done
    git rev-parse HEAD >"$dist.neu/commit.txt" 2>/dev/null || true
    rustc --version >>"$dist.neu/commit.txt"
    mv "$dist.neu" "$dist"
    echo "gebaut: $dist (signieren und hochladen: mysvc release)"
    ;;
*)
    sed -n '2,12p' "$0"
    exit 2
    ;;
esac
