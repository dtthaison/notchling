#!/bin/sh
set -eu

usage() {
  echo "usage: tools/release/smoke.sh <X.Y.Z> <Notchling.app or folder holding it>" >&2
  exit 2
}

[ $# -eq 2 ] || usage
VERSION="$1"
SOURCE="$2"
case "$VERSION" in
  *[!0-9.]* | .* | *. | *..*) usage ;;
esac

WORK="$(mktemp -d "${TMPDIR:-/tmp}/notchling-smoke.XXXXXX")"
PROFILE="$WORK/home"
APP="$WORK/Notchling.app"
BIN="$APP/Contents/MacOS/notchling"
DAEMON_PID=""

finish() {
  status=$?
  if [ -n "$DAEMON_PID" ]; then
    kill "$DAEMON_PID" 2>/dev/null || true
    wait "$DAEMON_PID" 2>/dev/null || true
  fi
  rm -rf "$WORK"
  exit "$status"
}
trap finish EXIT INT TERM

mkdir -p "$PROFILE/.claude"
if [ -d "$SOURCE" ]; then
  case "$SOURCE" in
    *.app) cp -R "$SOURCE" "$APP" ;;
    *) cp -R "$SOURCE/Notchling.app" "$APP" ;;
  esac
else
  echo "smoke: $SOURCE is not a folder" >&2
  exit 3
fi
[ -x "$BIN" ] || { echo "smoke: $BIN is missing" >&2; exit 3; }

export HOME="$PROFILE"
export CFFIXED_USER_HOME="$PROFILE"
export CLAUDE_CONFIG_DIR="$PROFILE/.claude"
export NOTCHLING_DATA_ROOT="$WORK/data"
unset ANTHROPIC_API_KEY ANTHROPIC_AUTH_TOKEN CLAUDE_CODE_OAUTH_TOKEN

"$BIN" daemon >"$WORK/daemon.log" 2>&1 &
DAEMON_PID=$!

tries=0
until OUT="$("$BIN" status --json 2>/dev/null)"; do
  tries=$((tries + 1))
  if [ "$tries" -ge "${SMOKE_TRIES:-30}" ] || ! kill -0 "$DAEMON_PID" 2>/dev/null; then
    echo "smoke: the daemon did not answer status --json" >&2
    tail -n 20 "$WORK/daemon.log" >&2 || true
    exit 4
  fi
  sleep "${SMOKE_WAIT:-1}"
done

FLAT="$(printf '%s' "$OUT" | tr -d ' \n\t')"
case "$FLAT" in
  *"\"version\":\"$VERSION\""*) ;;
  *) echo "smoke: status --json did not give version $VERSION: $OUT" >&2; exit 5 ;;
esac

echo "smoke: Notchling $VERSION answered status --json"
