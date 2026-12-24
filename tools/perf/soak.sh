#!/bin/sh
set -eu
usage() {
    echo "usage: tools/perf/soak.sh <results.json> | --data <data root>" >&2
    exit 2
}
case "${1:-}" in
--data)
    [ "$#" -eq 2 ] || usage
    mkdir -p "$2/perf"
    out="$2/perf/results.json"
    ;;
"") usage ;;
*)
    [ "$#" -eq 1 ] || usage
    out="$1"
    ;;
esac
case "$out" in
/*) ;;
*) out="$PWD/$out" ;;
esac
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
rm -f "$out" "$out.detail.json"
status=0
sh tools/perf/build.sh
NOTCHLING_PERF_OUT="$out" CARGO_INCREMENTAL=0 perl -e 'alarm shift; exec @ARGV' 600 \
    cargo test --release --locked -p notchling-app --test all idle_and_soak_stay_within_budgets -- --ignored --nocapture --test-threads=1 || status=1
if [ ! -f "$out" ]; then
    echo "the soak run wrote no results to $out" >&2
    exit 1
fi
PYTHONPATH=tools/guard perl -e 'alarm shift; exec @ARGV' 60 python3 -m guard perf --results "$out" || status=1
exit "$status"
