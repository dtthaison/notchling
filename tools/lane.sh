#!/bin/bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: tools/lane.sh <task.md> [--branch agent/<slug>] [--tool codex|agy] [--model <m>] [--rounds 4] [--dry-run]
       tools/lane.sh --help
EOF
}

TASK_ARG=""
BRANCH=""
TOOL="codex"
MODEL=""
MODEL_EXPLICIT=0
ROUNDS=4
DRY_RUN=0

if [[ $# -eq 0 ]]; then
  usage >&2
  exit 2
fi

while [[ $# -gt 0 ]]; do
  case "$1" in
    (--help|-h)
      usage
      exit 0
      ;;
    (--dry-run)
      DRY_RUN=1
      shift
      ;;
    (--branch)
      if [[ $# -lt 2 || -z "$2" ]]; then
        usage >&2
        exit 2
      fi
      BRANCH="$2"
      shift 2
      ;;
    (--tool)
      if [[ $# -lt 2 ]]; then
        usage >&2
        exit 2
      fi
      case "$2" in
        (codex|agy) TOOL="$2" ;;
        (*) usage >&2; exit 2 ;;
      esac
      shift 2
      ;;
    (--model)
      if [[ $# -lt 2 || -z "$2" ]]; then
        usage >&2
        exit 2
      fi
      MODEL="$2"
      MODEL_EXPLICIT=1
      shift 2
      ;;
    (--rounds)
      if [[ $# -lt 2 ]] || ! printf '%s' "$2" | grep -Eq '^[1-9][0-9]*$'; then
        usage >&2
        exit 2
      fi
      ROUNDS="$2"
      shift 2
      ;;
    (--*|-*)
      usage >&2
      exit 2
      ;;
    (*)
      if [[ -n "$TASK_ARG" ]]; then
        usage >&2
        exit 2
      fi
      TASK_ARG="$1"
      shift
      ;;
  esac
done

if ! TOPLEVEL="$(git rev-parse --show-toplevel 2>/dev/null)"; then
  echo "lane.sh must run inside a git repository (it resolves the repo from the current directory)" >&2
  exit 2
fi

LANE_JSON="$TOPLEVEL/.notchling/lane.json"
CFG_CHECK_CHANGED=""
CFG_CHECK_FULL=""
CFG_PREFIX="agent/"
CFG_BASE="origin/main"
CFG_RULES=""
CFG_BRIEF=""
CFG_PR_GH=""

lane_json_get() {
  python3 -I -c '
import json, sys
try:
    value = json.load(open(sys.argv[1], encoding="utf-8")).get(sys.argv[2], "")
except (OSError, ValueError, AttributeError):
    sys.exit(3)
print(value if isinstance(value, str) else "")
' "$LANE_JSON" "$1"
}

if [[ -f "$LANE_JSON" ]]; then
  for key in checkChanged checkFull branchPrefix base rules brief prGh; do
    if ! val="$(lane_json_get "$key")"; then
      echo "cannot read $LANE_JSON: it must be a JSON object of strings (checkChanged, checkFull, branchPrefix, base, rules, brief, prGh)" >&2
      exit 2
    fi
    case "$key" in
      (checkChanged) CFG_CHECK_CHANGED="$val" ;;
      (checkFull) CFG_CHECK_FULL="$val" ;;
      (branchPrefix) [[ -n "$val" ]] && CFG_PREFIX="$val" ;;
      (base) [[ -n "$val" ]] && CFG_BASE="$val" ;;
      (rules) CFG_RULES="$val" ;;
      (brief) CFG_BRIEF="$val" ;;
      (prGh) CFG_PR_GH="$val" ;;
    esac
  done
fi

if [[ -n "$CFG_CHECK_CHANGED" ]]; then
  CHECK_CMD="$CFG_CHECK_CHANGED"
  CHECK_SOURCE="$LANE_JSON"
elif [[ -f "$TOPLEVEL/tools/check.sh" ]]; then
  CHECK_CMD="tools/check.sh --changed"
  CHECK_SOURCE="$TOPLEVEL/tools/check.sh"
else
  echo "no checks found: add $LANE_JSON with {\"checkChanged\": \"<command>\"} (or a tools/check.sh in the repo)" >&2
  exit 2
fi
CHECK_FULL_CMD="$CFG_CHECK_FULL"
if [[ -z "$CHECK_FULL_CMD" && -f "$TOPLEVEL/tools/check.sh" && -z "$CFG_CHECK_CHANGED" ]]; then
  CHECK_FULL_CMD="tools/check.sh --full"
fi

BASE_REF="$CFG_BASE"
case "$BASE_REF" in
  (*/*) BASE_REMOTE="${BASE_REF%%/*}"; BASE_BRANCH="${BASE_REF#*/}" ;;
  (*) BASE_REMOTE="origin"; BASE_BRANCH="$BASE_REF"; BASE_REF="origin/$BASE_REF" ;;
esac

RULES_FILE="$CFG_RULES"
if [[ -z "$RULES_FILE" ]]; then
  for candidate in AGENTS.md CLAUDE.md; do
    if [[ -f "$TOPLEVEL/$candidate" ]]; then
      RULES_FILE="$candidate"
      break
    fi
  done
fi

DEFAULT_CODEX_MODEL="${NOTCHLING_LANE_CODEX_MODEL:-gpt-6.2-sol}"
DEFAULT_AGY_MODEL="${NOTCHLING_LANE_AGY_MODEL:-gemini-4-carbon}"
NOTCHLING_BIN="${NOTCHLING_BIN:-/Applications/Notchling.app/Contents/MacOS/notchling}"
DELEGATE_TIMEOUT="${NOTCHLING_LANE_TIMEOUT:-2400}"
CHECK_TIMEOUT="${NOTCHLING_LANE_CHECK_TIMEOUT:-3600}"

if [[ $MODEL_EXPLICIT -eq 0 ]]; then
  if [[ "$TOOL" == "codex" ]]; then
    MODEL="$DEFAULT_CODEX_MODEL"
  else
    MODEL="$DEFAULT_AGY_MODEL"
  fi
fi

TASK_PATH=""
if [[ -z "$TASK_ARG" ]]; then
  if [[ $DRY_RUN -eq 1 ]]; then
    TASK_ARG="task.md"
  else
    usage >&2
    exit 2
  fi
else
  if [[ ! -f "$TASK_ARG" ]]; then
    echo "task file not found: $TASK_ARG" >&2
    exit 2
  fi
  TASK_DIR="$(cd "$(dirname "$TASK_ARG")" && pwd)"
  TASK_PATH="$TASK_DIR/$(basename "$TASK_ARG")"
fi

extract_subject() {
  local file="$1"
  local heading
  heading="$(awk '
    /^#+[[:space:]]+/ {
      line = $0
      sub(/^#+[[:space:]]+/, "", line)
      sub(/[[:space:]]+$/, "", line)
      if (length(line) > 0) {
        print line
        exit
      }
    }
  ' "$file")"
  if [[ -n "$heading" ]]; then
    printf '%s' "$heading"
    return
  fi
  heading="$(awk 'NF { sub(/^[[:space:]]+/, ""); sub(/[[:space:]]+$/, ""); print; exit }' "$file")"
  printf '%s' "${heading:-Task}"
}

slugify() {
  printf '%s' "$1" \
    | tr '[:upper:]' '[:lower:]' \
    | tr -c 'a-z0-9-' '-' \
    | sed 's/--*/-/g;s/^-*//;s/-*$//' \
    | cut -c1-48 \
    | sed 's/-*$//'
}

if [[ -n "$TASK_PATH" ]]; then
  SUBJECT="$(extract_subject "$TASK_PATH")"
else
  SUBJECT="Task"
fi

if [[ -n "$BRANCH" ]]; then
  SLUG="$(slugify "${BRANCH#"$CFG_PREFIX"}")"
  if [[ -z "$SLUG" ]]; then
    SLUG="task"
  fi
else
  RAW_BASE="$(basename "$TASK_ARG")"
  RAW_STEM="${RAW_BASE#.}"
  RAW_STEM="${RAW_STEM%.md}"
  RAW_STEM="${RAW_STEM%.markdown}"
  RAW_STEM="${RAW_STEM%.txt}"
  STEM_SLUG="$(slugify "$RAW_STEM")"
  if [[ -n "$STEM_SLUG" && "$STEM_SLUG" != "task" ]]; then
    SLUG="$STEM_SLUG"
  else
    HEAD_SHORT="${SUBJECT%%(*}"
    SLUG="$(slugify "$HEAD_SHORT")"
    if [[ -z "$SLUG" ]]; then
      SLUG="task"
    fi
  fi
  BRANCH="$CFG_PREFIX$SLUG"
fi

if COMMON_DIR_RAW="$(git rev-parse --git-common-dir 2>/dev/null)" \
  && COMMON_DIR="$(cd "$COMMON_DIR_RAW" && pwd)" \
  && [[ "$(basename "$COMMON_DIR")" == ".git" ]]; then
  REPO_ROOT="$(cd "$COMMON_DIR/.." && pwd)"
else
  REPO_ROOT="$TOPLEVEL"
fi

WORKTREE="$REPO_ROOT/.claude/worktrees/$SLUG"

if [[ -n "$RULES_FILE" ]]; then
  BASE_BRIEF="Read .task.md and $RULES_FILE first; write failing tests first, then implement .task.md; follow the repo rules in $RULES_FILE; tests never touch real credentials, home config folders, Keychain or the network; do not run git commit."
else
  BASE_BRIEF="Read .task.md first; write failing tests first, then implement .task.md; follow the repo's conventions; tests never touch real credentials, home config folders, Keychain or the network; do not run git commit."
fi
if [[ -n "$CFG_BRIEF" ]]; then
  BASE_BRIEF="$BASE_BRIEF $CFG_BRIEF"
fi

if [[ $DRY_RUN -eq 1 ]]; then
  printf 'task: %s\n' "$TASK_ARG"
  printf 'subject: %s\n' "$SUBJECT"
  printf 'branch: %s\n' "$BRANCH"
  printf 'worktree: %s\n' "$WORKTREE"
  printf 'tool: %s\n' "$TOOL"
  printf 'model: %s\n' "$MODEL"
  printf 'rounds: %s\n' "$ROUNDS"
  printf 'checks: %s (from %s)\n' "$CHECK_CMD" "$CHECK_SOURCE"
  printf 'rules: %s\n' "${RULES_FILE:-none}"
  printf 'base: %s\n' "$BASE_REF"
  printf 'full check before merge: %s\n' "${CHECK_FULL_CMD:-none}"
  printf 'step 1: git -C %s fetch %s %s && git -C %s worktree add -b %s %s %s\n' "$REPO_ROOT" "$BASE_REMOTE" "$BASE_BRANCH" "$REPO_ROOT" "$BRANCH" "$WORKTREE" "$BASE_REF"
  printf 'step 1: copy %s -> %s/.task.md and add .task.md and .lane/ to git info/exclude\n' "$TASK_ARG" "$WORKTREE"
  printf 'step 2: %s delegate %s --model %s --effort high --write --folder %s --timeout %s -- "%s"\n' "$NOTCHLING_BIN" "$TOOL" "$MODEL" "$WORKTREE" "$DELEGATE_TIMEOUT" "$BASE_BRIEF"
  printf 'step 3: (cd %s && %s) [up to %s rounds; quota switch agy -> codex]\n' "$WORKTREE" "$CHECK_CMD" "$ROUNDS"
  printf 'step 4: git -C %s add -A (never .task.md or .lane/) && git -C %s commit -m "%s" && git -C %s push -u %s %s\n' "$WORKTREE" "$WORKTREE" "$SUBJECT" "$WORKTREE" "$BASE_REMOTE" "$BRANCH"
  printf 'step 5: %s pr create --draft --base %s --head %s --title "%s"\n' "${CFG_PR_GH:-gh}" "$BASE_BRANCH" "$BRANCH" "$SUBJECT"
  exit 0
fi

LANE_LOG=""
EARLY_LOGS=()

log_step() {
  local msg="$1"
  local ts line
  ts="$(date -u '+%Y-%m-%dT%H:%M:%SZ')"
  line="$ts $msg"
  if [[ -n "$LANE_LOG" ]]; then
    printf '%s\n' "$line" >>"$LANE_LOG"
  else
    EARLY_LOGS+=("$line")
  fi
  printf '%s\n' "$line" >&2
}

is_quota_error() {
  local file="$1"
  grep -Eiq "quota|can't run now|cannot run now|usage limit" "$file"
}

if [[ -e "$WORKTREE" ]]; then
  echo "worktree already exists: $WORKTREE" >&2
  exit 1
fi

log_step "fetching $BASE_REF in $REPO_ROOT"
git -C "$REPO_ROOT" fetch -q "$BASE_REMOTE" "$BASE_BRANCH" >&2

mkdir -p "$REPO_ROOT/.claude/worktrees"
log_step "creating worktree $WORKTREE on branch $BRANCH from $BASE_REF"
git -C "$REPO_ROOT" worktree add -q -b "$BRANCH" "$WORKTREE" "$BASE_REF" >&2

mkdir -p "$WORKTREE/.lane"
LANE_LOG="$WORKTREE/.lane/lane.log"
for entry in ${EARLY_LOGS[@]+"${EARLY_LOGS[@]}"}; do
  printf '%s\n' "$entry" >>"$LANE_LOG"
done

cp "$TASK_PATH" "$WORKTREE/.task.md"

EXCLUDE_FILE="$(git -C "$WORKTREE" rev-parse --git-path info/exclude)"
case "$EXCLUDE_FILE" in
  (/*) ;;
  (*) EXCLUDE_FILE="$WORKTREE/$EXCLUDE_FILE" ;;
esac
mkdir -p "$(dirname "$EXCLUDE_FILE")"
touch "$EXCLUDE_FILE"
for pat in ".task.md" "/.task.md" ".lane/" "/.lane/"; do
  if ! grep -qxF "$pat" "$EXCLUDE_FILE" 2>/dev/null; then
    printf '%s\n' "$pat" >>"$EXCLUDE_FILE"
  fi
done
log_step "copied .task.md and updated $EXCLUDE_FILE"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nl-lane.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT

TOOL_SWITCHED=0

run_delegate() {
  local round_num="$1"
  local brief="$2"
  local out_file="$WORKTREE/.lane/delegate-$round_num.log"
  local hard_limit=$((DELEGATE_TIMEOUT + 60))
  while true; do
    log_step "round $round_num: delegating to $TOOL ($MODEL)"
    local drc=0
    set +e
    perl -e 'alarm shift; exec @ARGV' "$hard_limit" \
      "$NOTCHLING_BIN" delegate "$TOOL" --model "$MODEL" --effort high \
      --write --folder "$WORKTREE" --timeout "$DELEGATE_TIMEOUT" -- "$brief" >"$out_file" 2>&1
    drc=$?
    set -e
    if [[ $drc -eq 0 ]]; then
      log_step "round $round_num: delegate $TOOL finished (exit 0)"
      return 0
    fi
    if is_quota_error "$out_file"; then
      if [[ $TOOL_SWITCHED -eq 0 ]]; then
        TOOL_SWITCHED=1
        local prev_tool="$TOOL"
        if [[ "$TOOL" == "agy" ]]; then
          TOOL="codex"
          MODEL="$DEFAULT_CODEX_MODEL"
        else
          TOOL="agy"
          MODEL="$DEFAULT_AGY_MODEL"
        fi
        log_step "round $round_num: quota error on $prev_tool; switching tool $prev_tool -> $TOOL (model $MODEL)"
        continue
      fi
      log_step "round $round_num: quota error on $TOOL after switching tools; stopping (exit 3)"
      echo "quota exhausted on both tools; worktree: $WORKTREE, logs: $WORKTREE/.lane" >&2
      exit 3
    fi
    log_step "round $round_num: delegate $TOOL exited with status $drc"
    return 0
  done
}

RUN_CHECK_CMD="$CHECK_CMD"
CHECK_FIRST="${CHECK_CMD%% *}"
case "$CHECK_FIRST" in
  (/*) ;;
  (*/*)
    if [[ ! -e "$WORKTREE/$CHECK_FIRST" && -e "$TOPLEVEL/$CHECK_FIRST" ]]; then
      RUN_CHECK_CMD="/bin/bash $TOPLEVEL/$CHECK_FIRST${CHECK_CMD#"$CHECK_FIRST"}"
    fi
    ;;
esac

CURRENT_BRIEF="$BASE_BRIEF"
CHECKS_PASSED=0
LAST_CHECK_OUTPUT=""
ROUND=1

while [[ $ROUND -le $ROUNDS ]]; do
  run_delegate "$ROUND" "$CURRENT_BRIEF"

  FULL_CHECK_LOG="$TMP_DIR/check-full-$ROUND.log"
  TAIL_CHECK_LOG="$WORKTREE/.lane/check-$ROUND.log"

  log_step "round $ROUND: running $RUN_CHECK_CMD"
  set +e
  (
    cd "$WORKTREE"
    perl -e 'alarm shift; exec @ARGV' "$CHECK_TIMEOUT" /bin/bash -c "$RUN_CHECK_CMD"
  ) >"$FULL_CHECK_LOG" 2>&1
  CRC=$?
  set -e

  tail -n 120 "$FULL_CHECK_LOG" >"$TAIL_CHECK_LOG"

  if [[ $CRC -eq 0 ]]; then
    log_step "round $ROUND: checks passed"
    CHECKS_PASSED=1
    LAST_CHECK_OUTPUT="$(cat "$TAIL_CHECK_LOG")"
    break
  fi

  log_step "round $ROUND: checks failed (exit $CRC), saved $TAIL_CHECK_LOG"
  if [[ $ROUND -lt $ROUNDS ]]; then
    FAIL_SUMMARY="$(cat "$TAIL_CHECK_LOG")"
    CURRENT_BRIEF="$BASE_BRIEF

Round $ROUND checks failed (see .lane/check-$ROUND.log). Fix only these failures:
$FAIL_SUMMARY"
  fi
  ROUND=$((ROUND + 1))
done

if [[ $CHECKS_PASSED -eq 0 ]]; then
  log_step "exhausted $ROUNDS rounds without passing checks (exit 2)"
  printf 'worktree: %s\nlogs: %s/.lane\n' "$WORKTREE" "$WORKTREE"
  exit 2
fi

log_step "staging changes (excluding .task.md and .lane/)"
git -C "$WORKTREE" add -A
git -C "$WORKTREE" reset -q HEAD -- .task.md .lane 2>/dev/null || true

STAGED_FORBIDDEN="$(git -C "$WORKTREE" diff --cached --name-only | awk '$0 == ".task.md" || $0 ~ /^\.lane(\/|$)/ { print }')"
if [[ -n "$STAGED_FORBIDDEN" ]]; then
  log_step "refusing to commit excluded files: $STAGED_FORBIDDEN"
  exit 1
fi

if git -C "$WORKTREE" diff --cached --quiet; then
  log_step "no changes staged to commit"
  echo "no changes to commit in $WORKTREE" >&2
  exit 1
fi

log_step "committing with subject: $SUBJECT"
git -C "$WORKTREE" commit -q -m "$SUBJECT" >&2

log_step "pushing branch $BRANCH to $BASE_REMOTE"
git -C "$WORKTREE" push -q -u "$BASE_REMOTE" "$BRANCH" >&2 2>&1

PR_BODY_FILE="$WORKTREE/.lane/pr-body.md"
{
  cat "$TASK_PATH"
  printf '\n\n## Check Summary\n\n%s\n%s\n%s\n' '```' "$LAST_CHECK_OUTPUT" '```'
  if [[ -n "$CHECK_FULL_CMD" ]]; then
    printf '\nBefore merge run: %s\n' "$CHECK_FULL_CMD"
  fi
} >"$PR_BODY_FILE"

log_step "creating draft PR against $BASE_BRANCH"
PR_URL="$(cd "$WORKTREE" && ${CFG_PR_GH:-gh} pr create --draft --base "$BASE_BRANCH" --head "$BRANCH" --title "$SUBJECT" --body-file "$PR_BODY_FILE")"
log_step "draft PR created: $PR_URL"
printf '%s\n' "$PR_URL"
