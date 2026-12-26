# shellcheck shell=bash
# Signaturschlüssel im macOS-Schlüsselbund. Wird von release.sh eingebunden.
#
# Der private Schlüssel steht nur im Schlüsselbund. Er geht über Rohre von
# Programm zu Programm, nie über eine Datei, eine Befehlszeile oder die Ausgabe.
# `printf` ist in der bash eingebaut und erscheint nicht in der Prozessliste.
SERVICE=${EINK_KEY_SERVICE:-eink-update-schluessel}
# Nur für Tests: ein eigener Schlüsselbund statt der Anmeldung.
KEYCHAIN=${EINK_KEYCHAIN:-}
OPENSSL=${OPENSSL:-$([ -x /opt/homebrew/bin/openssl ] && echo /opt/homebrew/bin/openssl || echo openssl)}

key_exists() { security find-generic-password -s "$SERVICE" -a "$1" ${KEYCHAIN:+"$KEYCHAIN"} >/dev/null 2>&1; }

key_new() {
    { set +x; } 2>/dev/null
    key_exists "$1" && { echo "Schlüssel „${1}“ gibt es schon, er wird nicht ersetzt." >&2; return 1; }
    local secret
    secret=$("$OPENSSL" genpkey -algorithm ed25519 -outform DER | base64 | tr -d '\n')
    [ ${#secret} -eq 64 ] || { echo "Schlüssel nicht erzeugt" >&2; return 1; }
    # -T "": Der Schlüsselbund fragt bei jedem Lesen nach.
    printf 'add-generic-password -s "%s" -a "%s" -D "Signaturschlüssel" %s -w "%s" %s\n' \
        "$SERVICE" "$1" "$([ -n "$KEYCHAIN" ] && echo -A || echo '-T ""')" "$secret" "${KEYCHAIN:+\"$KEYCHAIN\"}" |
        security -i >/dev/null
    secret=
    key_exists "$1"
}

# Privater Schlüssel (DER) auf stdout; nur in ein Rohr leiten.
key_read() {
    { set +x; } 2>/dev/null
    [ ! -t 1 ] || { echo "nicht aufs Terminal" >&2; return 1; }
    security find-generic-password -w -s "$SERVICE" -a "$1" ${KEYCHAIN:+"$KEYCHAIN"} | base64 -d
}

key_public() { "$OPENSSL" pkey -inform DER -in <(key_read "$1") -pubout -outform DER | tail -c 32 | xxd -p -c 64; }

# key_sign <name> <nachricht>: Signatur als Hexzahl
key_sign() { "$OPENSSL" pkeyutl -sign -rawin -keyform DER -inkey <(key_read "$1") -in "$2" | xxd -p -c 128; }

# key_verify <öffentlich hex> <nachricht> <signatur hex>
key_verify() {
    local pub sig rc=0
    pub=$(mktemp) sig=$(mktemp)
    # Fester DER-Kopf eines Ed25519-Schlüssels, dahinter die 32 Bytes.
    echo "302a300506032b6570032100$1" | xxd -r -p >"$pub"
    echo "$3" | xxd -r -p >"$sig"
    "$OPENSSL" pkeyutl -verify -rawin -pubin -keyform DER -inkey "$pub" -sigfile "$sig" -in "$2" >/dev/null || rc=1
    rm -f "${pub:?}" "${sig:?}"
    return $rc
}
