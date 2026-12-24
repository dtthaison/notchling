#!/bin/sh
set -eu
if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
    echo "usage: tools/perf/bench.sh <results.json> [<baseline.json>]" >&2
    exit 2
fi
out="$1"
baseline="${2:-}"
case "$out" in
/*) ;;
*) out="$PWD/$out" ;;
esac
case "$baseline" in
"" | /*) ;;
*) baseline="$PWD/$baseline" ;;
esac
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
log="$out.log"
mkdir -p "$(dirname "$out")"
status=0
sh tools/perf/build.sh > "$log" 2>&1 || status=1
if [ "$status" -eq 0 ]; then
    CARGO_INCREMENTAL=0 perl -e 'alarm shift; exec @ARGV' 600 \
        cargo test --release --locked -p notchling-app --test all -- --ignored --nocapture --test-threads=1 --exact bench_chat::bench_idle bench_chat::bench_scroll > "$log" 2>&1 || status=1
fi
if [ "$status" -ne 0 ]; then
    tail -40 "$log" >&2
    exit 1
fi
set -- --log "$log" --out "$out"
if [ -n "$baseline" ]; then
    set -- "$@" --baseline "$baseline"
fi
PYTHONPATH=tools/guard perl -e 'alarm shift; exec @ARGV' 60 python3 tools/perf/bench_compare.py "$@"
