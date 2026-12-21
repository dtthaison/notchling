#!/bin/sh
set -eu
usage() {
    echo "usage: tools/perf/gate.sh [--data <data root>]" >&2
    exit 2
}
data=""
case "${1:-}" in
"") ;;
--data) [ "$#" -eq 2 ] || usage; data="$2" ;;
*) usage ;;
esac
data="${data:-${NOTCHLING_DATA_ROOT:-$HOME/Library/Application Support/Notchling}}"
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
base=$(git merge-base HEAD origin/main 2>/dev/null || git merge-base HEAD main 2>/dev/null || echo HEAD)
changed=$( (git diff --name-only "$base" -- crates/app; git ls-files --others --exclude-standard -- crates/app) 2>/dev/null || true)
if [ -z "$changed" ]; then
    echo "perf: nothing under crates/app changed; idle and soak runs skipped"
    exit 0
fi
exec tools/perf/soak.sh --data "$data"
