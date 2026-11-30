#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 4 ]]; then
  echo "gh-bot-run: run through tools/gh-bot.sh" >&2
  exit 2
fi
app_id="$1"
repo="$2"
name="$3"
shift 3

var="$(printf '%s' "$name" | tr 'a-z-' 'A-Z_')_TOKEN"
if [[ -z "${!var:-}" ]]; then
  echo "gh-bot-run: \$$var is empty; is the secret saved in Notchling?" >&2
  exit 2
fi

pem() {
  KEY_VAR="$var" python3 -I -c '
import os, re, sys
raw = os.environ[os.environ["KEY_VAR"]].strip()
m = re.match(r"(-----BEGIN [A-Z ]+-----)(.*?)(-----END [A-Z ]+-----)", raw, re.S)
if not m:
    sys.exit("gh-bot-run: the secret is not a PEM private key")
body = re.sub(r"\s+", "", m.group(2))
lines = [body[i:i + 64] for i in range(0, len(body), 64)]
sys.stdout.write("\n".join([m.group(1), *lines, m.group(3)]) + "\n")
'
}

b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }

now="$(date +%s)"
header="$(printf '{"alg":"RS256","typ":"JWT"}' | b64url)"
payload="$(printf '{"iat":%d,"exp":%d,"iss":"%s"}' "$((now - 60))" "$((now + 540))" "$app_id" | b64url)"
signature="$(printf '%s.%s' "$header" "$payload" | openssl dgst -sha256 -sign <(pem) -binary | b64url)"
jwt="$header.$payload.$signature"

api() {
  local method="$1" path="$2"
  curl -sfS -X "$method" \
    -H @<(printf 'Authorization: Bearer %s\nAccept: application/vnd.github+json\nX-GitHub-Api-Version: 2022-11-28\n' "$jwt") \
    "https://api.github.com$path"
}

field() { python3 -I -c 'import json, sys; print(json.load(sys.stdin)[sys.argv[1]])' "$1"; }

installation="$(api GET "/repos/$repo/installation" | field id)" || {
  echo "gh-bot-run: the App $app_id is not installed on $repo" >&2
  exit 1
}
token="$(api POST "/app/installations/$installation/access_tokens" | field token)" || {
  echo "gh-bot-run: GitHub gave no installation token" >&2
  exit 1
}
unset "$var"
GH_TOKEN="$token" exec gh "$@"
