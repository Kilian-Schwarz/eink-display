#!/bin/bash
# Bringt eine signierte Version zu GitHub. Zeigt nur an, was geschähe; erst
# --ja führt es aus.
#
#   hochladen.sh version 2.1.0            Archive hochladen, noch sieht sie kein Rahmen
#   hochladen.sh image 2.1.0 <ordner>    SD-Image dazulegen (von bau.py)
#   hochladen.sh kanal vorschau 2.1.0     Vorschau-Rahmen bekommen sie in der nächsten Nacht
#   hochladen.sh kanal stabil 2.1.0       alle Rahmen, 3 bis 5 Tage nach dem ersten Sehen
#   hochladen.sh kanal stabil 2.0.9       Zurückziehen: wieder auf die vorige zeigen
#
# „stabil“ geht nur mit einer Version, die gerade in „vorschau“ steht, oder mit
# --zurueckziehen. Rahmen, die eine zurückgezogene Version schon haben, stuft
# niemand zurück: Für sie braucht es eine neue, höhere Version.
#
# Das GitHub-Token (nur dieses Repo, Contents: write) liegt im Schlüsselbund:
#   security add-generic-password -s eink-github-token -a github -T "" -w
# (-w am Ende ohne Wert: security fragt verdeckt danach)
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=${EINK_REPO:-Kilian-Schwarz/eink-display}
api=${EINK_API:-https://api.github.com}
uploads=${EINK_UPLOADS:-https://uploads.github.com}
web=${EINK_WEB:-https://github.com}
yes='' withdraw='' args=()
for a in "$@"; do
    case $a in --ja) yes=1 ;; --zurueckziehen) withdraw=1 ;; *) args+=("$a") ;; esac
done
set -- "${args[@]:-}"
die() { echo "Fehler: $*" >&2; exit 1; }

# Token über ein Rohr, nicht über die Befehlszeile. stdin bleibt für die Daten.
github() { # <curl-Argumente>
    { set +x; } 2>/dev/null
    curl -sS --fail-with-body -H 'Accept: application/vnd.github+json' --config <(
        printf 'header = "Authorization: Bearer %s"\n' \
            "${EINK_TEST_TOKEN:-$(security find-generic-password -w -s eink-github-token -a github)}"
    ) "$@"
}
field() { python3 -c 'import json,sys; d=json.load(sys.stdin); print(eval(sys.argv[1], {"d": d}))' "$1"; }
release_id() { github "$api/repos/$repo/releases/tags/$1" 2>/dev/null | field 'd["id"]' 2>/dev/null || true; }
create() { # <tag> <titel> <text>
    python3 -c 'import json,sys; print(json.dumps({"tag_name":sys.argv[1],"name":sys.argv[2],"body":sys.argv[3],"prerelease":True,"make_latest":"false"}))' "$@" |
        github -X POST --data-binary @- "$api/repos/$repo/releases" | field 'd["id"]'
}
upload() { # <release> <datei>
    github -X POST -H 'Content-Type: application/octet-stream' --upload-file "$2" \
        "$uploads/repos/$repo/releases/$1/assets?name=$(basename "$2")" >/dev/null
    echo "  hochgeladen: $(basename "$2")"
}

what=${1:-}
case $what in
version) v=${2:?Version fehlt} ;;
image) v=${2:?Version fehlt}; set -- "$1" "$2" "" "${3:-}" ;;
kanal)
    channel=${2:?vorschau oder stabil} v=${3:?Version fehlt}
    [[ $channel =~ ^(vorschau|stabil)$ ]] || die "Kanal ist vorschau oder stabil"
    ;;
*) sed -n '2,20p' "$0"; exit 2 ;;
esac
"$here/release.sh" pruefen "$v"
dist=${EINK_DIST:-$(cd "$here/../.." && pwd)/target/veroeffentlichung}/$v

if [ "$what" = image ]; then
    dir=${4:?Ordner mit dem Image fehlt}
    files=("$dir/bilderrahmen-$v.img.xz" "$dir/os_list.json" "$dir/SHA256SUMS-image")
    for f in "${files[@]}"; do [ -f "$f" ] || die "$f fehlt"; done
    echo "Image zu eink-$v in $repo: ${files[*]##*/}"
    [ -n "$yes" ] || { echo "Nichts geschehen. Mit --ja ausführen."; exit 0; }
    id=$(release_id "eink-$v")
    [ -n "$id" ] || die "erst: hochladen.sh version $v --ja"
    for f in "${files[@]}"; do upload "$id" "$f"; done
    exit 0
fi

if [ "$what" = version ]; then
    text=$(python3 "$here/changelog.py" "$v")
    printf '%s\n\n' "$text"
    echo "Veröffentlichung eink-$v in $repo mit $(cd "$dist" && ls eink-*.tar.gz update-*.json SHA256SUMS | tr '\n' ' ')"
    [ -n "$yes" ] || { echo "Nichts geschehen. Mit --ja ausführen."; exit 0; }
    [ -z "$(release_id "eink-$v")" ] || die "eink-$v gibt es schon"
    id=$(create "eink-$v" "E-Ink Display $v" "$text")
    for f in "$dist"/eink-*.tar.gz "$dist"/update-*.json "$dist/SHA256SUMS"; do upload "$id" "$f"; done
    exit 0
fi

[ -f "$dist/update-$channel-armv6.json" ] || die "erst: release.sh signieren $v $channel …"
# Rahmen dürfen nie auf ein Archiv zeigen, das fehlt oder anders ist.
for z in armv6 aarch64 x86_64; do
    curl -sSfL "$web/$repo/releases/download/eink-$v/eink-$z.tar.gz" | cmp - "$dist/eink-$z.tar.gz" ||
        die "eink-$z.tar.gz liegt nicht oder anders bei GitHub, erst: hochladen.sh version $v --ja"
done
if [ "$channel" = stabil ] && [ -z "$withdraw" ]; then
    curl -sSfL "$web/$repo/releases/download/kanal-vorschau/update-vorschau-armv6.json" | cmp -s - "$dist/update-vorschau-armv6.json" ||
        die "$v steht nicht in „vorschau“. Erst dort laufen lassen (Zurückziehen: --zurueckziehen)"
fi
echo "Kanal $channel zeigt danach auf $v"
[ -n "$yes" ] || { echo "Nichts geschehen. Mit --ja ausführen."; exit 0; }
id=$(release_id "kanal-$channel")
[ -n "$id" ] || id=$(create "kanal-$channel" "Updatekanal $channel" "Wird von den Bilderrahmen gelesen. Bitte nicht löschen.")
for z in armv6 aarch64 x86_64; do
    old=$(github "$api/repos/$repo/releases/$id/assets?per_page=100" | field "next((a['id'] for a in d if a['name'] == 'update-$channel-$z.json'), '')")
    # GitHub kann nicht ersetzen. In der Lücke bekommt ein Rahmen 404 und fragt
    # in der nächsten Nacht wieder.
    [ -z "$old" ] || github -X DELETE "$api/repos/$repo/releases/assets/$old" >/dev/null
    upload "$id" "$dist/update-$channel-$z.json"
done
