#!/bin/sh
set -eu
marker=$(git rev-parse --git-path regen-pending 2>/dev/null) || exit 1
: > "$marker"
echo "regen: kept our ${4:-file}, still conflicted: run tools/regen-all.sh, then git add it" >&2
exit 1
