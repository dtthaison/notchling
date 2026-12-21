#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
git config merge.regen.name "keep ours, then rebuild generated files with tools/regen-all.sh"
git config merge.regen.driver "sh tools/git-merge-regen.sh %O %A %B %P"
echo "registered the regen merge driver"
