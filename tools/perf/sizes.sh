#!/bin/sh
set -eu
if [ "$#" -ne 2 ]; then
    echo "usage: tools/perf/sizes.sh <Notchling.app> <results.json>" >&2
    exit 2
fi
bundle="$1"
out="$2"
app="$bundle/Contents/MacOS/notchling-app"
daemon="$bundle/Contents/MacOS/notchling"
for f in "$app" "$daemon"; do
    if [ ! -f "$f" ]; then
        echo "no binary at $f" >&2
        exit 1
    fi
done
app_bytes=$(wc -c < "$app" | tr -d ' ')
daemon_bytes=$(wc -c < "$daemon" | tr -d ' ')
awk -v a="$app_bytes" -v d="$daemon_bytes" 'BEGIN { printf "{\"app_binary_mb\": %.3f, \"daemon_binary_mb\": %.3f}\n", a / 1000000, d / 1000000 }' > "$out"
