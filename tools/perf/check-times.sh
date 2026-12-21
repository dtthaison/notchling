#!/bin/bash
set -euo pipefail

usage() {
    echo "usage: tools/perf/check-times.sh [--dry-run] <results.json>" >&2
}

dry=0
out=""
for arg in "$@"; do
    case "$arg" in
        --dry-run) dry=1 ;;
        --help|-h) usage; exit 0 ;;
        -*) usage; exit 2 ;;
        *)
            if [ -n "$out" ]; then
                usage
                exit 2
            fi
            out="$arg"
            ;;
    esac
done
if [ -z "$out" ]; then
    usage
    exit 2
fi

cd "$(dirname "$0")/../.."

lane_limit="${CHECK_TIMES_LANE_LIMIT:-300}"
full_limit="${CHECK_TIMES_FULL_LIMIT:-900}"
for value in "$lane_limit" "$full_limit"; do
    case "$value" in
        ''|*[!0-9]*) echo "check-times: limits are whole seconds" >&2; exit 2 ;;
    esac
done

run_timed() {
    local limit="$1"
    shift
    local answer
    set +e
    answer=$(python3 tools/perf/time_sets.py "$@" "$limit")
    local code=$?
    set -e
    if [ "$code" -ne 0 ]; then
        RUN_SECONDS=0
        RUN_STATUS=$code
        return
    fi
    RUN_SECONDS=${answer% *}
    RUN_STATUS=${answer#* }
}

lane_cmd=(lane)
full_cmd=(full)

if [ "$dry" -eq 1 ]; then
    lane_seconds="${CHECK_TIMES_FAKE_LANE:-0}"
    full_seconds="${CHECK_TIMES_FAKE_FULL:-0}"
    lane_status=0
    full_status=0
    echo "check-times: dry run, would run the ${lane_cmd[*]} set (the fast steps and the windows step, as a builder runs them, limit ${lane_limit}s) and the ${full_cmd[*]} set of .notchling/checks.json (limit ${full_limit}s)" >&2
else
    run_timed "$lane_limit" "${lane_cmd[0]}"
    lane_seconds=$RUN_SECONDS
    lane_status=$RUN_STATUS
    run_timed "$full_limit" "${full_cmd[0]}"
    full_seconds=$RUN_SECONDS
    full_status=$RUN_STATUS
fi

lane_ok=true
full_ok=true
if [ "$lane_status" -ne 0 ] || [ "$lane_seconds" -gt "$lane_limit" ]; then
    lane_ok=false
fi
if [ "$full_status" -ne 0 ] || [ "$full_seconds" -gt "$full_limit" ]; then
    full_ok=false
fi
dry_json=false
if [ "$dry" -eq 1 ]; then
    dry_json=true
fi
passed=false
if [ "$lane_ok" = true ] && [ "$full_ok" = true ]; then
    passed=true
fi

printf '{"machine": "%s", "dry_run": %s, "lane_checks": {"seconds": %s, "limit_seconds": %s, "exit_status": %s, "ok": %s}, "full_suite": {"seconds": %s, "limit_seconds": %s, "exit_status": %s, "ok": %s}, "passed": %s}\n' \
    "$(uname -sm)" "$dry_json" \
    "$lane_seconds" "$lane_limit" "$lane_status" "$lane_ok" \
    "$full_seconds" "$full_limit" "$full_status" "$full_ok" \
    "$passed" >"$out"

if [ "$passed" = true ]; then
    echo "check-times: lane checks ${lane_seconds}s (limit ${lane_limit}s), full suite ${full_seconds}s (limit ${full_limit}s)"
    exit 0
fi
[ "$lane_ok" = true ] || echo "check-times: FAIL, lane checks took ${lane_seconds}s (limit ${lane_limit}s, exit ${lane_status})" >&2
[ "$full_ok" = true ] || echo "check-times: FAIL, full suite took ${full_seconds}s (limit ${full_limit}s, exit ${full_status})" >&2
exit 1
