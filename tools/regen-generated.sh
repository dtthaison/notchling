#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
python3 tools/locale/gen.py
python3 tools/protocol/gen.py
NOTCHLING_UPDATE_GOLDEN=1 cargo test --locked -p notchling-events --test golden
NOTCHLING_UPDATE_GOLDEN=1 cargo test --locked -p notchling-notchlingd commands
