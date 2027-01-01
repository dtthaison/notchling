#!/bin/sh
set -u
if [ "$#" -eq 0 ]; then
    echo "usage: tools/check-tmp-clean.sh <command> [args...]" >&2
    exit 2
fi
base=${NL_TMP_BASE:-/tmp}
[ -w "$base" ] || base=${TMPDIR:-/tmp}
root=$(mktemp -d "$base/nl-tc.XXXXXX") || exit 2
root=$(cd "$root" && pwd -P) || exit 2
trap 'rm -rf "$root"' EXIT
trap 'trap - INT; kill -INT $$' INT
trap 'trap - TERM; kill -TERM $$' TERM
TMPDIR="$root" "$@"
status=$?
left=$(ls -A "$root")
if [ -n "$left" ]; then
    count=$(printf '%s\n' "$left" | wc -l | tr -d ' ')
    echo "tmp-clean: the command left $count entries in its temp folder:" >&2
    printf '%s\n' "$left" | sed -E 's/[0-9]+/N/g' | sort | uniq -c | sort -rn | head -200 >&2
    exit 1
fi
exit "$status"
