#!/bin/sh
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root"
base=$(git merge-base HEAD origin/main 2>/dev/null || git merge-base HEAD main 2>/dev/null || echo HEAD)
changed=$( (git diff --name-only "$base" -- crates/app; git ls-files --others --exclude-standard -- crates/app) 2>/dev/null || true)
if [ -z "$changed" ]; then
    echo "perf: nothing under crates/app changed; idle and soak runs skipped"
    exit 0
fi
out="${NOTCHLING_PERF_RESULTS:-${TMPDIR:-/tmp}/notchling-perf/results.json}"
mkdir -p "$(dirname "$out")"
status=0
tools/perf/soak.sh "$out" || status=1
if [ -n "${NOTCHLING_PERF_STORE:-}" ] && [ -f "$out" ]; then
    mkdir -p "$NOTCHLING_PERF_STORE"
    cp "$out" "$NOTCHLING_PERF_STORE/results.json"
    cp "$out.detail.json" "$NOTCHLING_PERF_STORE/results.json.detail.json" 2>/dev/null || true
fi
exit "$status"
