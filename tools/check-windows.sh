#!/bin/sh
set -u
cd "$(dirname "$0")/.." || exit 2
PATH="$PATH:$HOME/.cargo/bin"
target=x86_64-pc-windows-msvc
limit="${CHECK_WINDOWS_TIMEOUT:-1200}"
dir="${CARGO_TARGET_DIR:-/tmp/nl-target-windows}"
if ! rustup target list --installed 2>/dev/null | grep -qx "$target"; then
    echo "check-windows: FAIL, $target is not installed (rustup target add $target)"
    exit 2
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/nl-check-windows.XXXXXX") || exit 2
trap 'rm -rf "$work"' EXIT
log="$work/log"
printf '#!/bin/sh\nfor a in "$@"; do case "$a" in -out:*) : > "${a#-out:}";; esac; done\nexit 0\n' >"$work/ar"
chmod 755 "$work/ar"
start=$(date +%s)
perl -e '$SIG{INT} = "DEFAULT"; alarm shift; exec @ARGV' "$limit" \
    cargo check --workspace --tests --locked --target "$target" --target-dir "$dir" \
    --config build.incremental=false \
    --config 'env.CC_x86_64_pc_windows_msvc="/usr/bin/true"' \
    --config 'env.CXX_x86_64_pc_windows_msvc="/usr/bin/true"' \
    --config "env.AR_x86_64_pc_windows_msvc=\"$work/ar\"" \
    --message-format short >"$log" 2>&1
status=$?
elapsed=$(($(date +%s) - start))
if [ "$status" -eq 0 ]; then
    echo "check-windows: PASS in ${elapsed}s (cargo check --workspace --tests, $target; C code in ring and bundled sqlite is not compiled: macOS has no Windows C headers)"
    exit 0
fi
if [ "$status" -eq 142 ]; then
    echo "check-windows: FAIL, stopped after ${limit}s (CHECK_WINDOWS_TIMEOUT)"
    exit 1
fi
grep -E '^(error|[^ ]+\.rs:[0-9]+:[0-9]+: error)' "$log" | head -40
if ! grep -qE '^(error|[^ ]+\.rs:[0-9]+:[0-9]+: error)' "$log"; then
    tail -n 20 "$log"
fi
count=$(grep -cE '^[^ ]+\.rs:[0-9]+:[0-9]+: error' "$log")
echo "check-windows: FAIL in ${elapsed}s, $count errors for $target"
exit 1
