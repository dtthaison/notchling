#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
exec python3 -I "$here/try_build" "$@"
