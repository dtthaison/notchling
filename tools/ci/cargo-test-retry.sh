#!/usr/bin/env bash
set -o pipefail
SCOPE_ARGS="${SCOPE_ARGS:---workspace}"
read -ra scope <<< "$SCOPE_ARGS"
if cargo test "${scope[@]}" --locked --no-fail-fast 2>&1 | tee test.log; then exit 0; fi
awk '/^ +Running /{names=""} /^test .* \.\.\. FAILED$/{names=names" "$2} /^error: test failed, to rerun pass `/{match($0,/`[^`]*`/); print substr($0,RSTART+1,RLENGTH-2) "\t" names; names=""}' test.log > retry.tsv
test -s retry.tsv || exit 1
echo "::warning::Retrying failed tests once:"; cat retry.tsv
status=0
while IFS=$'\t' read -r target names; do
  if [ -z "$names" ] || [ "$target" = "--doc" ] || [[ "$target" == *" --doc" ]]; then status=1; continue; fi
  read -ra args <<< "$target"
  read -ra tests <<< "$names"
  out=$(cargo test --locked "${args[@]}" -- --exact "${tests[@]}" 2>&1) || status=1
  echo "$out"
  echo "$out" | grep -q "test result: ok. ${#tests[@]} passed" || status=1
done < retry.tsv
exit $status
