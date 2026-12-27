#!/bin/bash
# Baut und signiert eine Veröffentlichung auf dem Mac. Lädt nichts hoch, das
# macht hochladen.sh.
#
#   release.sh schluessel neu haupt        Schlüssel im Schlüsselbund anlegen
#   release.sh schluessel zeigen haupt     öffentlicher Schlüssel (Hex und Rust)
#   release.sh bauen 2.1.0                 Tests, drei Ziele, Prüfungen
#   release.sh schluessel quelle           öffentliche Schlüssel aus dem Quelltext
#   release.sh signieren 2.1.0 vorschau "Text für die Oberfläche" [haupt|reserve]
#   release.sh signieren 2.1.0 stabil "Text für die Oberfläche" [haupt|reserve]
#   release.sh pruefen 2.1.0               alles noch einmal nachrechnen
#
# Die Unterschrift gilt nur für einen Kanal. Erst die für „stabil“ macht eine
# Version für alle Rahmen annehmbar; Vorabversionen (2.1.0-rc.1) bekommen sie nie.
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
# message <angaben.json> <ziel> <kanal>: genau das, was signed_message in
# eink-device/src/update.rs bildet.
message() {
    python3 - "$@" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
notes = d["notes"].encode()
head = ["eink-update-v2", d["version"], *sys.argv[2:4], str(d["size"]), d["sha256"], str(len(notes)), ""]
sys.stdout.buffer.write("\n".join(head).encode() + notes)
PY
}
channel_ok() { # <kanal> <version>
    [[ $1 =~ ^(vorschau|stabil)$ ]] || die "Kanal ist vorschau oder stabil"
    [ "$1" = vorschau ] || [[ $2 != *-* ]] || die "$2 ist eine Vorabversion und bleibt in „vorschau“"
}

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
schluessel)
    [ "${2:-}" != quelle ] || { source_keys; exit 0; }
    name=${3:?Name fehlt, etwa haupt oder reserve}
    [[ $name =~ ^[a-z]+$ ]] || die "Name nur aus Kleinbuchstaben"
    case ${2:-} in
    neu) key_new "$name" && echo "Schlüssel „${name}“ liegt im Schlüsselbund." ;;
    zeigen)
        hex=$(key_public "$name")
        echo "Hex:  $hex"
        echo "Rust: Some([$(echo "$hex" | sed 's/../0x&, /g; s/, $//')])"
        ;;
    *) die "schluessel neu|zeigen|quelle" ;;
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
    channel=${3:?vorschau oder stabil}
    notes=${4:?Text für die Oberfläche fehlt}
    name=${5:-haupt}
    version_ok "$v"
    channel_ok "$channel" "$v"
    [ "${#notes}" -le 500 ] || die "der Text ist zu lang, die Oberfläche zeigt höchstens 500 Zeichen"
    dist=$(out "$v")
    [ -d "$dist" ] || die "erst bauen"
    pub=$(key_public "$name")
    [[ $(source_keys) == *"$pub"* ]] || die "der Schlüssel „${name}“ steht nicht im Programm, die Rahmen würden ablehnen"
    msg=$(mktemp)
    trap 'rm -f "${msg:?}"' EXIT
    for pair in $targets; do
        z=${pair%%:*}
        info=$dist/update-$channel-$z.json
        python3 - "$v" "$notes" "$z" "$dist" "$info.neu" "${EINK_REPO:-Kilian-Schwarz/eink-display}" <<'PY'
import hashlib, json, sys
v, notes, z, dist, out, repo = sys.argv[1:]
data = open(f"{dist}/eink-{z}.tar.gz", "rb").read()
info = {
    "version": v,
    "notes": notes,
    "url": f"https://github.com/{repo}/releases/download/eink-{v}/eink-{z}.tar.gz",
    "size": len(data),
    "sha256": hashlib.sha256(data).hexdigest(),
}
json.dump(info, open(out, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
PY
        message "$info.neu" "$z" "$channel" >"$msg"
        sig=$(key_sign "$name" "$msg")
        key_verify "$pub" "$msg" "$sig" || die "Signatur für $z stimmt nicht"
        python3 - "$info.neu" "$sig" <<'PY'
import json, sys
d = json.load(open(sys.argv[1], encoding="utf-8"))
d["signature"] = sys.argv[2]
json.dump(d, open(sys.argv[1], "w", encoding="utf-8"), ensure_ascii=False, indent=1)
PY
        mv "$info.neu" "$info"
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
    n=0
    for info in "$dist"/update-*.json; do
        name=$(basename "$info" .json)
        [[ $name =~ ^update-(vorschau|stabil)-(armv6|aarch64|x86_64)$ ]] || die "unbekannte Datei $name"
        channel=${BASH_REMATCH[1]} z=${BASH_REMATCH[2]}
        channel_ok "$channel" "$v"
        message "$info" "$z" "$channel" >"$msg"
        read -r mv size sum sig < <(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(d["version"], d["size"], d["sha256"], d["signature"])' "$info")
        tgz=$dist/eink-$z.tar.gz
        [ "$mv" = "$v" ] && [ "$size" = "$(wc -c <"$tgz" | tr -d ' ')" ] && [ "$sum" = "$(shasum -a 256 "$tgz" | cut -d' ' -f1)" ] ||
            die "$name passt nicht zum Archiv"
        good=
        for k in $(source_keys); do key_verify "$k" "$msg" "$sig" 2>/dev/null && good=1; done
        [ -n "$good" ] || die "$name: keine gültige Signatur"
        echo "$channel, $z: Signatur gültig"
        n=$((n + 1))
    done
    [ "$n" -gt 0 ] && [ $((n % 3)) = 0 ] || die "nicht für jedes Gerät signiert"
    echo "bereit: $dist"
    ;;
*)
    sed -n '2,18p' "$0"
    exit 2
    ;;
esac
