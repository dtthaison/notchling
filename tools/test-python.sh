#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
TMPDIR=$(sh tools/test-temp.sh $$)
export TMPDIR
trap 'rm -rf "$TMPDIR"' EXIT
status=0
for suite in guard agents ci release protocol locale sound perf try_build; do
    echo "== tools/$suite"
    PYTHONPATH="tools/guard" python3 -m unittest discover -s "tools/$suite/tests" -t "tools/$suite" || status=1
done
exit $status
