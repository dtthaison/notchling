#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
PYTHONPATH=tools/guard exec python3 -m guard tier-replay "$@"
