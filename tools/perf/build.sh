#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
CARGO_INCREMENTAL=0 exec perl -e 'alarm shift; exec @ARGV' 2400 \
    cargo test --release --locked -p notchling-app --test all --no-run
