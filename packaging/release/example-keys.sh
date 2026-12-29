# shellcheck shell=sh
# Sourced by release.sh and package.sh: refuses the example files with their
# public throwaway keys unless EINK_PROBE=1 (a trial for this computer only).
refuse_example() { # <config file>
    [ "${EINK_PROBE:-0}" != 1 ] || return 0
    case $1 in */example/*) echo "Fehler: $1 ist eine Beispieldatei mit Wegwerfschlüsseln" >&2; exit 1 ;; esac
    if grep -qiE '98b740e2648cfac0da97afc362b6b3eb|a240995e434f72351734b326286434af|\.example\.(com|net)' "$1"; then
        echo "Fehler: $1 enthält Wegwerfschlüssel oder Beispieladressen" >&2
        exit 1
    fi
}
