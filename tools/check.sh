#!/bin/bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: tools/check.sh --changed [<base>]
       tools/check.sh --full
       tools/check.sh --help

Modes:
  --changed [<base>]  Fast dev loop against <base> (default: origin/main) plus uncommitted changes.
  --full              Full pre-merge CI gates (Rust workspace, Guard, Protocol, Locale, Flutter).
  --help              Show this help text.
EOF
}

if [[ $# -eq 0 ]]; then
  usage >&2
  exit 2
fi

MODE=""
BASE=""
BASE_EXPLICIT=0

case "$1" in
  --help|-h)
    if [[ $# -ne 1 ]]; then
      usage >&2
      exit 2
    fi
    usage
    exit 0
    ;;
  --changed)
    if [[ $# -gt 2 ]]; then
      usage >&2
      exit 2
    fi
    MODE="changed"
    if [[ $# -eq 2 ]]; then
      BASE="$2"
      BASE_EXPLICIT=1
    fi
    ;;
  --full)
    if [[ $# -ne 1 ]]; then
      usage >&2
      exit 2
    fi
    MODE="full"
    ;;
  *)
    usage >&2
    exit 2
    ;;
esac

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(git rev-parse --show-toplevel 2>/dev/null || (cd "$SCRIPT_DIR/.." && pwd))"
cd "$REPO_ROOT"

export PATH="$PATH:$HOME/.cargo/bin"

BRANCH_RAW="$(git symbolic-ref --quiet --short HEAD 2>/dev/null || git rev-parse --short HEAD 2>/dev/null || echo detached)"
BRANCH_SAFE="$(printf '%s' "$BRANCH_RAW" | tr -c 'A-Za-z0-9._-' '-' | sed 's/^-*//;s/-*$//' | cut -c1-64)"
if [[ -z "$BRANCH_SAFE" ]]; then
  BRANCH_SAFE="detached"
fi
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/tmp/nl-target-$BRANCH_SAFE}"
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
CARGO_DENY_FLAGS=()
FLUTTER_PUB_FLAGS=()
TESTS="${NOTCHLING_CHECK_TESTS:-1}"
ONLY=()
if [[ "$TESTS" != "0" && "$TESTS" != "1" ]]; then
  ONLY=(--config "$TESTS")
  if grep -qF "[target.'cfg(unix)']" .cargo/config.toml 2>/dev/null; then
    every="'cfg(all())'"
    unix="'cfg(unix)'"
    ONLY=(--config "${TESTS/"$every"/$unix}")
  fi
fi
SUITES=()
read -r -a SUITES <<< "${NOTCHLING_CHECK_SUITES:-}"
if [[ "${NOTCHLING_CHECK_OFFLINE:-0}" == "1" ]]; then
  export CARGO_NET_OFFLINE=true
  CARGO_DENY_FLAGS=(--locked --offline)
  FLUTTER_PUB_FLAGS=(--offline --enforce-lockfile)
fi

FAST_TIMEOUT="${CHECK_FAST_TIMEOUT:-300}"
GUARD_TIMEOUT="${CHECK_GUARD_TIMEOUT:-900}"
PYTHON_TIMEOUT="${CHECK_PYTHON_TIMEOUT:-900}"
CRATE_TIMEOUT="${CHECK_CRATE_TIMEOUT:-600}"
CLIPPY_TIMEOUT="${CHECK_CLIPPY_TIMEOUT:-900}"
WORKSPACE_TEST_TIMEOUT="${CHECK_WORKSPACE_TEST_TIMEOUT:-1800}"
RETRY_TIMEOUT="${CHECK_RETRY_TIMEOUT:-180}"
FLUTTER_TIMEOUT="${CHECK_FLUTTER_TIMEOUT:-900}"

FLAKY_FILE="tools/flaky-tests.txt"
if [[ ! -f "$FLAKY_FILE" && -f "$SCRIPT_DIR/flaky-tests.txt" ]]; then
  FLAKY_FILE="$SCRIPT_DIR/flaky-tests.txt"
fi

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nl-check.XXXXXX")"
trap 'rm -rf "$TMP_DIR"' EXIT
TEST_TEMP="$(sh "$SCRIPT_DIR/test-temp.sh" $$)"
trap 'rm -rf "$TMP_DIR" "$TEST_TEMP"' EXIT

STEP_NAMES=()
STEP_STATUSES=()
STEP_TIMES=()
PASS_COUNT=0
FAIL_COUNT=0
ONLY_TESTS=1
PYTHON_FAILED=""
SUITE_START="$(date +%s)"

count_passed() {
  if [[ -f "$2" ]]; then
    awk -v name="$1" '
      /^test result: / { passed += $4 }
      /^Ran [0-9]+ tests? in / { passed += $2 }
      /^(OK|FAILED) \(/ { n = split($0, facts, "="); for (i = 2; i <= n; i++) passed -= facts[i] }
      END { if (passed > 0) print "PASSED: " passed " tests of " name }
    ' "$2"
  fi
}

failed_python_tests() {
  awk '
    /^== tools\/[^ ]+$/ { suite = $2 }
    /^(FAIL|ERROR): / && !seen[suite, $2, $3]++ { named[suite]++; if (shown++ < 50) print suite ": " $2 " " $3 }
    /^== tools\/[^ ]+ failed$/ && !named[$2] { print $2 }
  ' "$1"
}

record_step() {
  local name="$1"
  local status="$2"
  local elapsed="$3"
  local log_file="$4"
  STEP_NAMES+=("$name")
  STEP_STATUSES+=("$status")
  STEP_TIMES+=("${elapsed}s")
  if [[ "$status" == "PASS" ]]; then
    PASS_COUNT=$((PASS_COUNT + 1))
    echo "PASS $name ${elapsed}s"
    count_passed "$name" "$log_file"
    if [[ -f "$log_file" ]]; then
      awk -F'skipped=' -v name="$name" '
        /^OK \(/ && NF > 1 { left += $2 }
        END { if (left) print "NOT RUN: " left " tests of " name " can\047t run here" }
      ' "$log_file"
    fi
  else
    FAIL_COUNT=$((FAIL_COUNT + 1))
    echo "FAIL $name ${elapsed}s"
    count_passed "$name" "$log_file"
    if [[ -f "$log_file" ]]; then
      tail -n 40 "$log_file"
      if [[ "$name" == "test-python" ]]; then
        PYTHON_FAILED="$(failed_python_tests "$log_file")"
      fi
    fi
  fi
}

note_failed() {
  if [[ -n "${NOTCHLING_CHECK_FAILED:-}" ]]; then
    printf '%s\t%s\n' "$1" "$2" >>"$NOTCHLING_CHECK_FAILED"
  fi
}

note_programs() {
  if [[ -n "${NOTCHLING_CHECK_PROGRAMS:-}" ]]; then
    awk '
      /^ +(Running|Doc-tests) / || /^(Started the tests of |test result: )/ || /^error: (doc)?test failed/ ||
      /^failures:$/ || /^test .* \.\.\. FAILED$/ || /^  process didn.t exit successfully/
    ' "$1" >>"$NOTCHLING_CHECK_PROGRAMS"
  fi
}

run_step() {
  local name="$1"
  local limit="$2"
  shift 2
  local idx="${#STEP_NAMES[@]}"
  local log_file="$TMP_DIR/step-$idx.log"
  local t0 t1 elapsed rc
  t0="$(date +%s)"
  set +e
  perl -e '$SIG{INT} = "DEFAULT"; alarm shift; exec @ARGV' "$limit" "$@" >"$log_file" 2>&1
  rc=$?
  set -e
  t1="$(date +%s)"
  elapsed=$((t1 - t0))
  if [[ $rc -eq 0 ]]; then
    record_step "$name" "PASS" "$elapsed" "$log_file"
  else
    record_step "$name" "FAIL" "$elapsed" "$log_file"
    ONLY_TESTS=0
    note_failed "-" "$name"
  fi
}

is_flaky_test() {
  local full_name="$1"
  local short_name="${full_name##*::}"
  if [[ ! -f "$FLAKY_FILE" ]]; then
    return 1
  fi
  awk -v full="$full_name" -v short="$short_name" '
    {
      sub(/#.*/, "")
      gsub(/^[[:space:]]+|[[:space:]]+$/, "")
      if ($0 != "" && ($0 == full || $0 == short)) {
        found = 1
        exit 0
      }
    }
    END { exit(found ? 0 : 1) }
  ' "$FLAKY_FILE"
}

extract_failed_tests() {
  local log_file="$1"
  local out_tsv="$2"
  awk '
    /^[[:space:]]*Running / { cur = "" }
    /^test [^[:space:]]+ \.\.\. FAILED$/ {
      total++
      cur = (cur == "" ? $2 : cur " " $2)
    }
    /^error(\[E[0-9]+\])?: could not compile/ || /^error: doctest failed/ { bad = 1 }
    /^error: test failed, to rerun pass `/ {
      line = $0
      sub(/^[^`]*`/, "", line)
      sub(/`.*$/, "", line)
      if (line == "--doc" || line ~ / --doc$/ || cur == "") {
        bad = 1
      } else {
        n = split(cur, arr, " ")
        for (i = 1; i <= n; i++) {
          if (arr[i] != "") {
            print line "\t" arr[i]
            emitted++
          }
        }
      }
      cur = ""
    }
    END {
      if (bad || total == 0 || emitted != total) {
        exit 1
      }
    }
  ' "$log_file" >"$out_tsv"
}

add_itest() {
  local seen
  for seen in ${ITESTS[@]+"${ITESTS[@]}"}; do
    [[ "$seen" == "$1" ]] && return 0
  done
  ITESTS+=("$1")
}

run_cargo_test_step() {
  local name="$1"
  local limit="$2"
  shift 2
  local idx="${#STEP_NAMES[@]}"
  local log_file="$TMP_DIR/step-$idx.log"
  local retry_tsv="$TMP_DIR/retry-$idx.tsv"
  local rerun_log="$TMP_DIR/rerun-$idx.log"
  local default_pkg=""
  local prev=""
  local arg
  for arg in "$@"; do
    if [[ "$prev" == "-p" ]]; then
      default_pkg="$arg"
      break
    fi
    prev="$arg"
  done

  local t0 t1 elapsed rc
  t0="$(date +%s)"
  set +e
  perl -e '$SIG{INT} = "DEFAULT"; alarm shift; exec @ARGV' "$limit" env TMPDIR="$TEST_TEMP" cargo test "$@" >"$log_file" 2>&1
  rc=$?
  set -e
  note_programs "$log_file"

  if [[ $rc -eq 0 ]]; then
    t1="$(date +%s)"
    elapsed=$((t1 - t0))
    record_step "$name" "PASS" "$elapsed" "$log_file"
    return
  fi

  if [[ $rc -eq 101 ]] && extract_failed_tests "$log_file" "$retry_tsv"; then
    local all_rescued=1
    local target full_name
    while IFS=$'\t' read -r target full_name; do
      if [[ -z "$full_name" ]]; then
        continue
      fi
      local noted="$target"
      if [[ " $target " != *" -p "* && -n "$default_pkg" ]]; then
        noted="-p $default_pkg $target"
      fi
      note_failed "$noted" "$full_name"
      if [[ -n "${NOTCHLING_CHECK_FAILED:-}" ]] || ! is_flaky_test "$full_name"; then
        all_rescued=0
        continue
      fi
      local target_words=()
      read -r -a target_words <<< "$target"
      local rerun_args=()
      if [[ ${#ONLY[@]} -gt 0 && "${target_words[0]:-}" == "-p" ]]; then
        rerun_args=("${ONLY[@]}" --workspace)
        target_words=("${target_words[@]:2}")
      elif [[ " $target " != *" -p "* && -n "$default_pkg" ]]; then
        rerun_args+=("-p" "$default_pkg")
      fi
      if [[ ${#target_words[@]} -gt 0 ]]; then
        rerun_args+=("${target_words[@]}")
      fi
      local rescued_one=0
      local rrc
      for _ in 1 2; do
        set +e
        perl -e '$SIG{INT} = "DEFAULT"; alarm shift; exec @ARGV' "$RETRY_TIMEOUT" \
          env TMPDIR="$TEST_TEMP" cargo test --locked ${rerun_args[@]+"${rerun_args[@]}"} -- --exact "$full_name" >"$rerun_log" 2>&1
        rrc=$?
        set -e
        if [[ $rrc -eq 0 ]] && grep -q "test result: ok\. 1 passed" "$rerun_log"; then
          rescued_one=1
          echo "FLAKY ${full_name##*::}"
          break
        fi
      done
      if [[ $rescued_one -eq 0 ]]; then
        all_rescued=0
        cat "$rerun_log" >>"$log_file"
      fi
    done <"$retry_tsv"

    t1="$(date +%s)"
    elapsed=$((t1 - t0))
    if [[ $all_rescued -eq 1 ]]; then
      record_step "$name" "PASS" "$elapsed" "$log_file"
    else
      record_step "$name" "FAIL" "$elapsed" "$log_file"
    fi
    return
  fi

  t1="$(date +%s)"
  elapsed=$((t1 - t0))
  record_step "$name" "FAIL" "$elapsed" "$log_file"
  ONLY_TESTS=0
  note_failed "-" "$name"
}

crate_pkg_name() {
  local manifest="$1"
  awk '
    /^\[package\]$/ { in_pkg = 1; next }
    /^\[/ { in_pkg = 0 }
    in_pkg && /^name[[:space:]]*=/ {
      sub(/^[^"]*"/, "")
      sub(/".*$/, "")
      print
      exit
    }
  ' "$manifest"
}

crate_has_lib() {
  local crate_dir="$1"
  [[ -f "$crate_dir/src/lib.rs" ]] || grep -q '^\[lib\]' "$crate_dir/Cargo.toml"
}

run_flutter_analyze() {
  run_step "phone-analyze" "$FLUTTER_TIMEOUT" bash -euo pipefail -c '
    cd apps/flutter
    mkdir -p assets/viz/vendor assets/viz/fonts assets/models
    touch assets/models/ggml-small-q5_1.bin
    flutter pub get "$@"
    flutter gen-l10n
    git diff --exit-code -- lib/l10n
    flutter analyze --no-pub
  ' bash ${FLUTTER_PUB_FLAGS[@]+"${FLUTTER_PUB_FLAGS[@]}"}
}

run_flutter_test() {
  run_step "phone-test" "$FLUTTER_TIMEOUT" bash -euo pipefail -c '
    cd apps/flutter
    mkdir -p assets/viz/vendor assets/viz/fonts assets/models
    touch assets/models/ggml-small-q5_1.bin
    flutter pub get "$@"
    flutter test --no-pub
  ' bash ${FLUTTER_PUB_FLAGS[@]+"${FLUTTER_PUB_FLAGS[@]}"}
}

if [[ "$MODE" == "changed" ]]; then
  if [[ $BASE_EXPLICIT -eq 1 ]]; then
    if ! git rev-parse --verify --quiet "$BASE" >/dev/null; then
      echo "unknown base revision: $BASE" >&2
      exit 2
    fi
  else
    if git rev-parse --verify --quiet origin/main >/dev/null; then
      BASE="origin/main"
    elif git rev-parse --verify --quiet main >/dev/null; then
      BASE="main"
    else
      BASE="HEAD"
    fi
  fi

  CHANGED_LIST="$TMP_DIR/changed.txt"
  {
    git diff --name-only "$BASE"...HEAD
    git diff --name-only
    git diff --name-only --cached
    git ls-files --others --exclude-standard
  } | awk 'NF' | sort -u >"$CHANGED_LIST"

  CRATES=()
  LOCALE_CHANGED=0
  PROTOCOL_CHANGED=0
  PYTHON_CHANGED=0
  FLUTTER_CHANGED=0

  while IFS= read -r path; do
    if [[ -z "$path" ]]; then
      continue
    fi
    case "$path" in
      crates/*/*)
        rest="${path#crates/}"
        cname="${rest%%/*}"
        if [[ -f "crates/$cname/Cargo.toml" ]]; then
          already=0
          for existing in ${CRATES[@]+"${CRATES[@]}"}; do
            if [[ "$existing" == "$cname" ]]; then
              already=1
              break
            fi
          done
          if [[ $already -eq 0 ]]; then
            CRATES+=("$cname")
          fi
        fi
        if [[ "$cname" == "locale" ]]; then
          LOCALE_CHANGED=1
        fi
        if [[ "$cname" == "protocol" ]]; then
          PROTOCOL_CHANGED=1
        fi
        ;;
    esac
    case "$path" in
      locales/*) LOCALE_CHANGED=1 ;;
      protocol/*) PROTOCOL_CHANGED=1 ;;
      tools/*.py|tools/test-python.sh) PYTHON_CHANGED=1 ;;
      apps/flutter/*) FLUTTER_CHANGED=1 ;;
    esac
  done <"$CHANGED_LIST"

  for cname in ${CRATES[@]+"${CRATES[@]}"}; do
    pkg="$(crate_pkg_name "crates/$cname/Cargo.toml")"
    if [[ -z "$pkg" ]]; then
      continue
    fi
    run_step "clippy:$pkg" "$CRATE_TIMEOUT" \
      cargo clippy -p "$pkg" --all-targets --locked -- -D warnings
    if crate_has_lib "crates/$cname"; then
      run_cargo_test_step "test:$pkg" "$CRATE_TIMEOUT" \
        -p "$pkg" --lib --locked
    else
      run_cargo_test_step "test:$pkg" "$CRATE_TIMEOUT" \
        -p "$pkg" --bins --locked --no-fail-fast
    fi

    ITESTS=()
    ITEST_SHARED=0
    while IFS= read -r path; do
      case "$path" in
        "crates/$cname/tests/"*)
          rel="${path#"crates/$cname/tests/"}"
          if [[ "$rel" != */* && "$rel" == *.rs ]]; then
            add_itest "${rel%.rs}"
          elif [[ "$rel" == */* && -f "crates/$cname/tests/${rel%%/*}/main.rs" ]]; then
            add_itest "${rel%%/*}"
          else
            ITEST_SHARED=1
          fi
          ;;
      esac
    done <"$CHANGED_LIST"

    if [[ $ITEST_SHARED -eq 1 ]]; then
      ITESTS=()
      for tf in "crates/$cname/tests/"*.rs "crates/$cname/tests/"*/main.rs; do
        if [[ -f "$tf" ]]; then
          rel_tf="${tf#"crates/$cname/tests/"}"
          if [[ "$rel_tf" == */* ]]; then
            add_itest "${rel_tf%%/*}"
          else
            add_itest "${rel_tf%.rs}"
          fi
        fi
      done
    fi

    for stem in ${ITESTS[@]+"${ITESTS[@]}"}; do
      run_cargo_test_step "itest:$pkg:$stem" "$CRATE_TIMEOUT" \
        -p "$pkg" --test "$stem" --locked
    done
  done

  run_step "cargo-fmt" "$FAST_TIMEOUT" cargo fmt --all --check
  run_step "strip-comments" "$FAST_TIMEOUT" python3 tools/strip_comments.py --check
  run_step "guard-lint" "$GUARD_TIMEOUT" env PYTHONPATH=tools/guard python3 -m guard lint
  if [[ ${#CRATES[@]} -gt 0 && -f tools/check-windows.sh && "${NOTCHLING_CHECK_WINDOWS:-1}" == "1" ]]; then
    run_step "check-windows" "$CLIPPY_TIMEOUT" sh tools/check-windows.sh
  fi

  if [[ $LOCALE_CHANGED -eq 1 ]]; then
    run_step "locale-gen" "$FAST_TIMEOUT" python3 tools/locale/gen.py --check
  fi
  if [[ $PROTOCOL_CHANGED -eq 1 ]]; then
    run_step "protocol-gen" "$FAST_TIMEOUT" python3 tools/protocol/gen.py --check
  fi
  if [[ $PYTHON_CHANGED -eq 1 ]]; then
    run_step "test-python" "$PYTHON_TIMEOUT" sh tools/test-python.sh
  fi
  if [[ $FLUTTER_CHANGED -eq 1 && "${NOTCHLING_CHECK_FLUTTER:-1}" == "1" ]]; then
    run_flutter_analyze
    run_flutter_test
  fi
else
  run_step "cargo-fmt" "$FAST_TIMEOUT" cargo fmt --all --check
  run_step "rust-clippy" "$CLIPPY_TIMEOUT" \
    cargo clippy --workspace --all-targets --locked -- -D warnings
  if [[ -f tools/check-windows.sh && "${NOTCHLING_CHECK_WINDOWS:-1}" == "1" ]]; then
    run_step "check-windows" "$CLIPPY_TIMEOUT" sh tools/check-windows.sh
    if [[ -n "${NOTCHLING_CHECK_FAILED:-}" ]]; then
      rm -rf "$CARGO_TARGET_DIR/x86_64-pc-windows-msvc" || true
    fi
  fi
  if [[ "${NOTCHLING_CHECK_DENY:-1}" == "1" ]]; then
    DENY_PARTS=()
    if [[ "${NOTCHLING_CHECK_ADVISORIES:-1}" != "1" ]]; then
      DENY_PARTS=(bans licenses sources)
    fi
    run_step "rust-deny" "$FAST_TIMEOUT" cargo deny ${CARGO_DENY_FLAGS[@]+"${CARGO_DENY_FLAGS[@]}"} \
      check ${DENY_PARTS[@]+"${DENY_PARTS[@]}"}
  fi
  if [[ "$TESTS" != "0" ]]; then
    run_cargo_test_step "rust-test" "$WORKSPACE_TEST_TIMEOUT" \
      ${ONLY[@]+"${ONLY[@]}"} --workspace --locked --no-fail-fast
  fi
  run_step "strip-comments" "$FAST_TIMEOUT" python3 tools/strip_comments.py --check
  if [[ "${SUITES[*]-}" != "0" ]]; then
    run_step "test-python" "$PYTHON_TIMEOUT" sh tools/test-python.sh ${SUITES[@]+"${SUITES[@]}"}
  fi
  run_step "guard-lint" "$GUARD_TIMEOUT" env PYTHONPATH=tools/guard python3 -m guard lint
  run_step "guard-rules" "$GUARD_TIMEOUT" env PYTHONPATH=tools/guard python3 -m guard rules
  run_step "guard-pins" "$GUARD_TIMEOUT" env PYTHONPATH=tools/guard python3 -m guard pins
  run_step "guard-codeowners" "$GUARD_TIMEOUT" env PYTHONPATH=tools/guard python3 -m guard codeowners --check
  run_step "guard-rulesets" "$GUARD_TIMEOUT" env PYTHONPATH=tools/guard python3 -m guard rulesets
  run_step "guard-claudemd" "$GUARD_TIMEOUT" env PYTHONPATH=tools/guard python3 -m guard claudemd
  run_step "guard-featuremap" "$GUARD_TIMEOUT" env PYTHONPATH=tools/guard python3 -m guard featuremap
  run_step "guard-perf" "$GUARD_TIMEOUT" env PYTHONPATH=tools/guard python3 -m guard perf
  run_step "protocol-gen" "$FAST_TIMEOUT" python3 tools/protocol/gen.py --check
  run_step "locale-gen" "$FAST_TIMEOUT" python3 tools/locale/gen.py --check
  if [[ "${NOTCHLING_CHECK_FLUTTER:-1}" == "1" ]]; then
    run_flutter_analyze
    run_flutter_test
  fi
fi

SUITE_END="$(date +%s)"
SUITE_ELAPSED=$((SUITE_END - SUITE_START))

echo ""
echo "Summary:"
printf '%-6s  %-8s  %s\n' "STATUS" "TIME" "STEP"
i=0
while [[ $i -lt ${#STEP_NAMES[@]} ]]; do
  printf '%-6s  %-8s  %s\n' "${STEP_STATUSES[$i]}" "${STEP_TIMES[$i]}" "${STEP_NAMES[$i]}"
  i=$((i + 1))
done
echo "$PASS_COUNT passed, $FAIL_COUNT failed (total ${SUITE_ELAPSED}s)"
if [[ -n "$PYTHON_FAILED" ]]; then
  printf '\nFailed Python tests:\n%s\n' "$PYTHON_FAILED"
fi

if [[ $FAIL_COUNT -gt 0 ]]; then
  if [[ $ONLY_TESTS -eq 1 && -n "${NOTCHLING_CHECK_FAILED:-}" ]]; then
    exit 3
  fi
  exit 1
fi
exit 0
