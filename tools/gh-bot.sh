#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: tools/gh-bot.sh <gh arguments...>

Runs gh as the repository's GitHub App, so a pull request it opens is the bot's and the
maintainer can approve it. Reads .notchling/gh-bot.json: {"appId": "...", "repo": "owner/name",
"secret": "<Notchling vault name of the App's private key>"}. The key never leaves Notchling's
secret runner; the installation token lives for one hour and only in gh's environment.
EOF
}

if [[ $# -eq 0 || "$1" == "-h" || "$1" == "--help" ]]; then
  usage
  [[ $# -eq 0 ]] && exit 2
  exit 0
fi

root="$(git rev-parse --show-toplevel)"
conf="$root/.notchling/gh-bot.json"
if [[ ! -f "$conf" ]]; then
  echo "gh-bot: no $conf" >&2
  exit 2
fi
fields="$(python3 -I -c '
import json, sys
c = json.load(open(sys.argv[1], encoding="utf-8"))
for k in ("appId", "repo", "secret"):
    v = c.get(k)
    if not isinstance(v, (str, int)) or not str(v).strip():
        sys.exit(3)
    print(str(v).strip())
' "$conf")" || { echo "gh-bot: $conf needs appId, repo and secret" >&2; exit 2; }
app_id="$(sed -n 1p <<<"$fields")"
repo="$(sed -n 2p <<<"$fields")"
secret="$(sed -n 3p <<<"$fields")"

notchling="${NOTCHLING_BIN:-/Applications/Notchling.app/Contents/MacOS/notchling}"
exec "$notchling" secret "$secret" -- "$root/tools/gh-bot-run.sh" "$app_id" "$repo" "$secret" "$@"
