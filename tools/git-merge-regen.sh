#!/bin/sh
set -eu
marker=$(git rev-parse --git-path regen-pending 2>/dev/null) || exit 0
: > "$marker"
echo "regen: kept our ${4:-file}; run tools/regen-all.sh after the merge" >&2
exit 0
