#!/bin/sh
set -eu
if [ "$#" -ne 1 ]; then
    echo "usage: tools/perf/soak.sh <results.json>" >&2
    exit 2
fi
out="$1"
case "$out" in
/*) ;;
*) out="$PWD/$out" ;;
esac
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
rm -f "$out" "$out.detail.json"
status=0
NOTCHLING_PERF_OUT="$out" CARGO_INCREMENTAL=0 perl -e 'alarm shift; exec @ARGV' 1500 \
    cargo test --release --locked -p notchling-app --test all idle_and_soak_stay_within_budgets -- --ignored --nocapture --test-threads=1 || status=1
if [ ! -f "$out" ]; then
    echo "the soak run wrote no results to $out" >&2
    exit 1
fi
PYTHONPATH=tools/guard perl -e 'alarm shift; exec @ARGV' 60 python3 -m guard perf --results "$out" || status=1
exit "$status"
