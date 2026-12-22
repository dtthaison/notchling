#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

mode=write
case "${1:-}" in
    "") ;;
    --check) mode=check ;;
    *) echo "usage: tools/regen-all.sh [--check]" >&2; exit 2 ;;
esac

status=0

step() {
    echo "== $*"
    "$@" || status=1
}

golden() {
    if [ "$mode" = write ]; then
        step env NOTCHLING_UPDATE_GOLDEN=1 UPDATE_GOLDEN=1 cargo test --locked "$@"
    else
        step env -u NOTCHLING_UPDATE_GOLDEN -u UPDATE_GOLDEN cargo test --locked "$@"
    fi
}

if [ "$mode" = write ]; then
    step python3 tools/locale/gen.py
    step python3 tools/protocol/gen.py
else
    step python3 tools/locale/gen.py --check
    step python3 tools/protocol/gen.py --check
fi
golden -p notchling-events --test all -- golden::
golden -p notchling-notchlingd --lib commands
golden -p notchling-notchlingd --test all -- service_files::
golden -p notchling-engine --test all -- provider_matrix::
golden -p notchling-engine --lib -- github::needs the_github_repo_steps_match_the_golden
golden -p notchling-cluster --lib -- the_workspace_plans_match_the_golden
golden -p notchling-work --lib -- checks::golden_tests

if [ "$mode" = write ] && [ "$status" -eq 0 ]; then
    rm -f "$(git rev-parse --git-path regen-pending)"
fi
exit "$status"
