#!/bin/bash
# Wie hochladen.sh, aber ohne GitHub-Token: Das signierte Paket geht mit dem
# gewöhnlichen git-Zugang in einen Zweig ausgabe/…, dort veröffentlicht es
# veroeffentlichen.yml. Zeigt nur an, was geschähe; erst --ja führt es aus.
#
#   uebergeben.sh version 2.1.0            Archive veröffentlichen
#   uebergeben.sh kanal vorschau 2.1.0     Kanal auf diese Version zeigen lassen
#   uebergeben.sh kanal stabil 2.1.0       erst, wenn sie in „vorschau“ steht
#   uebergeben.sh kanal stabil 2.0.9 --zurueckziehen
#
# Ansehen: https://github.com/<repo>/actions und /releases
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=${EINK_REPO:-Kilian-Schwarz/eink-display}
remote=${EINK_REMOTE:-git@github.com:$repo.git}
web=${EINK_WEB:-https://github.com}
die() { echo "Fehler: $*" >&2; exit 1; }
yes='' withdraw='' args=()
for a in "$@"; do
    case $a in --ja) yes=1 ;; --zurueckziehen) withdraw=1 ;; *) args+=("$a") ;; esac
done
set -- "${args[@]:-}"
case ${1:-} in
version) what=version channel=vorschau v=${2:?Version fehlt} ;;
kanal) what=kanal channel=${2:?vorschau oder stabil} v=${3:?Version fehlt} ;;
*) sed -n '2,12p' "$0"; exit 2 ;;
esac
[[ $channel =~ ^(vorschau|stabil)$ ]] || die "Kanal ist vorschau oder stabil"
"$here/release.sh" pruefen "$v"
dist=${EINK_DIST:-$(cd "$here/../.." && pwd)/target/veroeffentlichung}/$v
[ -f "$dist/update-$channel-armv6.json" ] || die "erst: release.sh signieren $v $channel …"
file() { curl -sSfL "$web/$repo/releases/download/$1" 2>/dev/null; }
if [ "$what" = version ]; then
    ! file "eink-$v/SHA256SUMS" >/dev/null || die "eink-$v gibt es schon"
    files=("$dist"/eink-*.tar.gz "$dist"/update-*.json "$dist/SHA256SUMS")
else
    for z in armv6 aarch64 x86_64; do
        file "eink-$v/eink-$z.tar.gz" | cmp -s - "$dist/eink-$z.tar.gz" ||
            die "eink-$z.tar.gz liegt nicht oder anders bei GitHub, erst: uebergeben.sh version $v --ja"
    done
    if [ "$channel" = stabil ] && [ -z "$withdraw" ]; then
        file kanal-vorschau/update-vorschau-armv6.json | cmp -s - "$dist/update-vorschau-armv6.json" ||
            die "$v steht nicht in „vorschau“. Erst dort laufen lassen (Zurückziehen: --zurueckziehen)"
    fi
    files=("$dist"/update-"$channel"-*.json)
fi
branch=ausgabe/$what-$channel-$v
echo "Zweig $branch in $repo mit: ${files[*]##*/}"
[ -n "$yes" ] || { echo "Nichts geschehen. Mit --ja ausführen."; exit 0; }
W=$(mktemp -d "${TMPDIR:-/tmp}/eink-ausgabe.XXXXXX")
trap 'rm -rf "${W:?}"' EXIT
cp "${files[@]}" "$W/"
echo "$what $channel $v" >"$W/AUFTRAG"
python3 -c 'import json,sys; print(json.load(open(sys.argv[1], encoding="utf-8"))["notes"])' "$dist/update-$channel-armv6.json" >"$W/HINWEIS"
mkdir -p "$W/.github/workflows"
cp "$here/veroeffentlichen.yml" "$W/.github/workflows/"
g() { git -C "$W" -c core.hooksPath=/dev/null -c commit.gpgsign=false "$@"; }
g init -q -b ausgabe
# Name und Adresse wie im letzten Commit des Projekts, nicht aus der Einstellung dieses Rechners.
who() { git -C "$here" log -1 --format="$1" 2>/dev/null | grep . || echo eink-display; }
g config user.name "$(who %an)"
g config user.email "$(who %ae)"
g add -A -f
g commit -q -m "Ausgabe $v"
g push -q "$remote" "HEAD:refs/heads/$branch"
echo "übergeben, in ein bis zwei Minuten fertig: $web/$repo/actions"
