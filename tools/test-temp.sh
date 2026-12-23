#!/bin/sh
set -eu
LC_ALL=C
export LC_ALL
run="${1:-$PPID}"
root="${NOTCHLING_TEST_TEMP:-/var/tmp}/nlt-$(id -u)"

usual_place() {
    [ -n "${NEXTEST_ENV:-}" ] || mktemp -d "${TMPDIR:-/tmp}/nlt.XXXXXX"
    exit 0
}

ended() {
    case "$(kill -0 "$1" 2>&1)" in
        *"No such process"*) return 0 ;;
        *) return 1 ;;
    esac
}

remove() {
    rm -rf "$1" 2>/dev/null && return 0
    chmod -R u+rwx "$1" 2>/dev/null || true
    rm -rf "$1" 2>/dev/null || true
}

case "$root" in
    /*) ;;
    *) usual_place ;;
esac
if [ -L "$root" ] || ! mkdir -p -m 700 "$root" 2>/dev/null || [ ! -O "$root" ] || [ ! -w "$root" ]; then
    usual_place
fi
for old in "$root"/*; do
    pid="${old##*/}"
    case "$pid" in
        "" | *[!0-9]*) continue ;;
    esac
    if [ "$pid" = "$run" ] || ended "$pid"; then
        remove "$old"
    fi
done
mkdir -m 700 "$root/$run" 2>/dev/null || usual_place
if [ -n "${NEXTEST_ENV:-}" ]; then
    echo "TMPDIR=$root/$run" >> "$NEXTEST_ENV"
else
    echo "$root/$run"
fi
