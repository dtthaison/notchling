#!/bin/sh
set -u
cd "$(dirname "$0")/.." || exit 2
PATH="$PATH:$HOME/.cargo/bin"
target=x86_64-pc-windows-msvc
limit="${CHECK_WINDOWS_TIMEOUT:-1200}"
dir="${CARGO_TARGET_DIR:-/tmp/nl-target-windows}"
mode=all
base=""
case "${1:-}" in
    "") ;;
    --changed) mode=changed; base="${2:-}" ;;
    *) echo "usage: tools/check-windows.sh [--changed [<base>]]" >&2; exit 2 ;;
esac
if [ "$mode" = changed ] && git rev-parse --git-dir >/dev/null 2>&1; then
    if [ -z "$base" ]; then
        for candidate in origin/main main; do
            if git rev-parse --verify --quiet "$candidate" >/dev/null 2>&1; then
                base="$candidate"
                break
            fi
        done
    fi
    if [ -n "$base" ] && git merge-base "$base" HEAD >/dev/null 2>&1; then
        if committed=$(git diff --name-only "$base"...HEAD 2>/dev/null); then
            files=$({
                printf '%s\n' "$committed"
                git diff --name-only
                git diff --name-only --cached
                git ls-files --others --exclude-standard
            } 2>/dev/null)
            if ! printf '%s\n' "$files" | grep -qE '(\.rs$|(^|/)Cargo\.(toml|lock)$)'; then
                echo "check-windows: SKIP, the diff against $base touches no Rust files"
                exit 0
            fi
        else
            echo "check-windows: the diff against $base can't be read, running the full check"
        fi
    elif [ -n "$base" ]; then
        echo "check-windows: no merge base with $base, running the full check"
    fi
fi
if ! rustup target list --installed 2>/dev/null | grep -qx "$target"; then
    if [ "$mode" = changed ]; then
        echo "check-windows: SKIP, $target is not installed (rustup target add $target)"
        exit 0
    fi
    echo "check-windows: FAIL, $target is not installed (rustup target add $target)"
    exit 1
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/nl-check-windows.XXXXXX") || exit 2
trap 'rm -rf "$work"' EXIT
log="$work/log"
printf '#!/bin/sh\nfor a in "$@"; do case "$a" in -out:*) : > "${a#-out:}";; esac; done\nexit 0\n' >"$work/ar"
chmod 755 "$work/ar"
start=$(date +%s)
perl -e '$limit = shift; $pid = fork; if (!$pid) { setpgrp(0, 0); exec @ARGV; exit 127 } setpgrp($pid, $pid); for $n (qw(TERM INT HUP)) { $SIG{$n} = sub { kill $_[0], -$pid } } $SIG{ALRM} = sub { kill "TERM", -$pid; select(undef, undef, undef, 2); kill "KILL", -$pid; exit 142 }; alarm $limit; 1 while waitpid($pid, 0) < 0 && $!{EINTR}; $s = $?; exit($s & 127 ? 128 + ($s & 127) : $s >> 8)' "$limit" \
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
