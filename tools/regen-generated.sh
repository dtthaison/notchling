#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
python3 tools/locale/gen.py
python3 tools/protocol/gen.py
NOTCHLING_UPDATE_GOLDEN=1 cargo test --locked -p notchling-events --test all -- golden::
NOTCHLING_UPDATE_GOLDEN=1 cargo test --locked -p notchling-notchlingd commands
NOTCHLING_UPDATE_GOLDEN=1 cargo test --locked -p notchling-engine --test all -- provider_matrix::
NOTCHLING_UPDATE_GOLDEN=1 cargo test --locked -p notchling-engine --lib github::needs
NOTCHLING_UPDATE_GOLDEN=1 cargo test --locked -p notchling-notchlingd --test all -- service_files::
