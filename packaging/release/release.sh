#!/bin/bash
# Baut und signiert eine Veröffentlichung auf dem Mac. Lädt nichts hoch, das
# macht hochladen.sh.
#
#   release.sh schluessel neu haupt        Schlüssel im Schlüsselbund anlegen
#   release.sh schluessel zeigen haupt     öffentlicher Schlüssel (Hex und Rust)
#   release.sh bauen 2.1.0                 Tests, drei Ziele, Prüfungen
#   release.sh signieren 2.1.0 "Text für die Oberfläche" [haupt|reserve]
#   release.sh pruefen 2.1.0               alles noch einmal nachrechnen
#
# Ergebnis: target/veroeffentlichung/<version>/
# EINK_DOPPELT=1 baut zweimal und vergleicht. EINK_RUN stellt cargo etwas voran.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
rust=$(cd "$here/../.." && pwd)
# shellcheck source=schluessel.sh
. "$here/schluessel.sh"
targets="armv6:arm-unknown-linux-musleabihf aarch64:aarch64-unknown-linux-musl x86_64:x86_64-unknown-linux-musl"

die() { echo "Fehler: $*" >&2; exit 1; }
# Beide Schlüssel, wie sie im Quelltext stehen (None: keine Zeile).
source_keys() {
    python3 - "${EINK_KEYS_FILE:-$rust/crates/eink-device/src/update.rs}" <<'PY'
import re, sys
text = open(sys.argv[1]).read()
for name in ("PUBLIC_KEY", "NEXT_KEY"):
    m = re.search(rf"pub const {name}: Option<\[u8; 32\]> =\s*(None|Some\(\[(.*?)\]\))", text, re.S)
    if m and m[2]:
        parts = [int(x, 0) for x in m[2].replace(";", ",").split(",") if x.strip()]
        assert len(parts) == 32, f"{name}: {len(parts)} Bytes"
        print(bytes(parts).hex())
PY
}
version_ok() { [[ $1 =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || die "Version $1 ist unbrauchbar"; }
out() { echo "${EINK_DIST:-$rust/target/veroeffentlichung}/$1"; }
message() { printf 'eink-update-v1\n%s\n%s\n' "$1" "$2"; cat "$(out "$1")/eink-$2.tar.gz"; }

build_into() { # <zielordner von cargo>
    local pair
    export SOURCE_DATE_EPOCH=0 CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=$1
    # Sonst stünden Ordnernamen dieses Rechners im Programm.
    export RUSTFLAGS="--remap-path-prefix=$rust=/eink --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo --remap-path-prefix=$HOME=/home"
    for pair in $targets; do
        ${EINK_RUN:-} cargo zigbuild --locked --release -j "${EINK_JOBS:-2}" -p eink-app --target "${pair#*:}"
    done
}

case ${1:-} in
schluessel)
    name=${3:?Name fehlt, etwa haupt oder reserve}
    [[ $name =~ ^[a-z]+$ ]] || die "Name nur aus Kleinbuchstaben"
    case ${2:-} in
    neu) key_new "$name" && echo "Schlüssel „${name}“ liegt im Schlüsselbund." ;;
    zeigen)
        hex=$(key_public "$name")
        echo "Hex:  $hex"
        echo "Rust: Some([$(echo "$hex" | sed 's/../0x&, /g; s/, $//')])"
        ;;
    *) die "schluessel neu|zeigen" ;;
    esac
    ;;
bauen)
    v=${2:?Version fehlt}
    version_ok "$v"
    cd "$rust"
    grep -q "^version = \"$v\"$" Cargo.toml || die "in Cargo.toml steht eine andere Version als $v"
    [ -z "$(git status --porcelain -- . 2>/dev/null)" ] || [ "${EINK_UNSAUBER:-0}" = 1 ] || die "es gibt nicht committete Änderungen"
    keys=$(source_keys)
    [ -n "$keys" ] || die "PUBLIC_KEY ist None: Ein solches Programm nähme nie wieder ein Update an"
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
    echo "gebaut: $dist (noch nicht signiert)"
    ;;
signieren)
    v=${2:?Version fehlt}
    notes=${3:?Text für die Oberfläche fehlt}
    name=${4:-haupt}
    version_ok "$v"
    dist=$(out "$v")
    [ -d "$dist" ] || die "erst bauen"
    pub=$(key_public "$name")
    [[ $(source_keys) == *"$pub"* ]] || die "der Schlüssel „${name}“ steht nicht im Programm, die Rahmen würden ablehnen"
    msg=$(mktemp)
    trap 'rm -f "${msg:?}"' EXIT
    for pair in $targets; do
        z=${pair%%:*}
        message "$v" "$z" >"$msg"
        sig=$(key_sign "$name" "$msg")
        key_verify "$pub" "$msg" "$sig" || die "Signatur für $z stimmt nicht"
        python3 - "$v" "$notes" "$z" "$sig" "$dist" "${EINK_REPO:-Kilian-Schwarz/eink-display}" <<'PY'
import json, os, sys
v, notes, z, sig, dist, repo = sys.argv[1:]
info = {
    "version": v,
    "notes": notes,
    "url": f"https://github.com/{repo}/releases/download/eink-{v}/eink-{z}.tar.gz",
    "signature": sig,
    "size": os.path.getsize(f"{dist}/eink-{z}.tar.gz"),
}
with open(f"{dist}/update-{z}.json", "w") as f:
    json.dump(info, f, ensure_ascii=False, indent=1)
PY
    done
    (cd "$dist" && shasum -a 256 eink-*.tar.gz update-*.json >SHA256SUMS)
    "$0" pruefen "$v"
    ;;
pruefen)
    v=${2:?Version fehlt}
    dist=$(out "$v")
    (cd "$dist" && shasum -a 256 -c SHA256SUMS)
    msg=$(mktemp)
    trap 'rm -f "${msg:?}"' EXIT
    for pair in $targets; do
        z=${pair%%:*}
        message "$v" "$z" >"$msg"
        read -r mv size sig < <(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(d["version"], d["size"], d["signature"])' "$dist/update-$z.json")
        [ "$mv" = "$v" ] && [ "$size" = "$(wc -c <"$dist/eink-$z.tar.gz" | tr -d ' ')" ] || die "update-$z.json passt nicht zum Archiv"
        good=
        for k in $(source_keys); do key_verify "$k" "$msg" "$sig" 2>/dev/null && good=1; done
        [ -n "$good" ] || die "$z: keine gültige Signatur"
        echo "$z: Signatur gültig"
    done
    echo "bereit: $dist"
    ;;
*)
    sed -n '2,14p' "$0"
    exit 2
    ;;
esac
