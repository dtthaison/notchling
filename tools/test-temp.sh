#!/bin/sh
set -eu
LC_ALL=C
export LC_ALL
run="${1:-$PPID}"
marked="${2:-}"
root="${NOTCHLING_TEST_TEMP:-/var/tmp}/nlt-$(id -u)"

usual_place() {
    if [ -z "${NEXTEST_ENV:-}" ]; then
        folder="$(mktemp -d "${TMPDIR:-/tmp}/nlt.XXXXXX")"
        [ -z "$marked" ] || : >"$folder.mine"
        echo "$folder"
    fi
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

numbered() {
    case "$1" in
        "" | *[!0-9]*) return 1 ;;
    esac
}

drop() {
    if [ -L "$1.mine" ] || [ ! -f "$1.mine" ]; then
        return 0
    fi
    if [ ! -L "$1" ] && [ -d "$1" ] && [ -O "$1" ]; then
        remove "$1"
    fi
    if [ -L "$1" ] || [ ! -e "$1" ]; then
        rm -f "$1.mine"
    fi
}

short_place() {
    case "$root" in
        /*) [ ! -L "$root" ] && [ -O "$root" ] && [ -w "$root" ] ;;
        *) return 1 ;;
    esac
}

if [ "$run" = "--remove" ]; then
    name="${marked##*/}"
    if [ "$marked" = "$root/$name" ]; then
        if numbered "$name" && short_place; then
            drop "$marked"
        fi
    elif [ "$marked" = "${TMPDIR:-/tmp}/$name" ]; then
        case "$name" in
            nlt.??????) drop "$marked" ;;
        esac
    fi
    exit 0
fi

case "$root" in
    /*) ;;
    *) usual_place ;;
esac
if [ -L "$root" ] || ! mkdir -p -m 700 "$root" 2>/dev/null || ! short_place; then
    usual_place
fi
for mark in "$root"/*.mine; do
    old="${mark%.mine}"
    pid="${old##*/}"
    if numbered "$pid" && { [ "$pid" = "$run" ] || ended "$pid"; }; then
        drop "$old"
    fi
done
mkdir -m 700 "$root/$run" 2>/dev/null || usual_place
rm -f "$root/$run.mine"
: >"$root/$run.mine"
if [ -n "${NEXTEST_ENV:-}" ]; then
    echo "TMPDIR=$root/$run" >> "$NEXTEST_ENV"
else
    echo "$root/$run"
fi
