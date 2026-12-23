from __future__ import annotations

import bisect
import functools
import json
import os
import re
import subprocess
from collections import Counter
from dataclasses import dataclass, replace
from pathlib import Path
from typing import Callable, Dict, FrozenSet, Iterable, List, Optional, Pattern, Sequence, Tuple

from guard import capability, weakening
from guard.changes import ASSET_EXTS, Change
from guard.zones import fold, glob_regex

T0, T1, T2 = "T0", "T1", "T2"
ORDER = {T0: 0, T1: 1, T2: 2}
CONFIG_PATH = ".notchling/delivery.json"
BUILT_IN = "built-in"
STATUS_MAX = 140
MAX_PER_RULE = 8
WEAK_EDIT_RULE = "WEAK-TEST-EDIT"


def _words(text: str) -> Tuple[str, ...]:
    return tuple(text.split())


FLOOR = _words("""
.notchling/** .github/** **/CODEOWNERS **/AGENTS.md **/CLAUDE.md **/.claude/** **/.gitattributes .gitmodules
**/Cargo.toml Cargo.lock **/package.json **/*lock.json **/bun.lock* **/yarn.lock **/pnpm-lock.yaml **/pubspec.*
**/Package.swift **/Package.resolved **/Podfile* **/go.mod **/go.sum **/requirements*.txt **/pyproject.toml
**/Gemfile* **/build.rs **/Dockerfile* **/docker-compose* **/migrations/** deny.toml rust-toolchain.toml
.notchling/delivery.json .github/workflows/** .github/rulesets/** tools/github/** protocol/** crates/protocol/**
docs/notes/** docs/decisions/** docs/policies/** GOVERNANCE.md **/*token* **/*keychain* **/*oauth* **/*credential*
**/*secret* **/*login* crates/engine/src/vault/** crates/engine/src/accounts/** crates/engine/src/consent/** crates/cluster/src/worker_switch*
crates/app/src/accounts/** crates/notchlingd*/src/accounts_* crates/notchlingd*/src/accounts/** crates/notchlingd*/src/vault_* crates/notchlingd*/src/vault/** crates/notchlingd*/src/switch* crates/notchlingd*/src/switch/**
crates/engine/src/app_update/** crates/app/src/welcome/updates.rs tools/release/** crates/engine/src/delivery/**
crates/work/src/delivery/** crates/work/src/release/** crates/work/src/checks/** crates/work/src/delegate_ledger/**
crates/engine/src/checks/** crates/core/src/guard/** crates/notchlingd*/src/delivery_* crates/notchlingd*/src/delivery/** crates/notchlingd*/src/checks_* crates/notchlingd*/src/checks/**
crates/notchlingd*/src/autonomy_* crates/notchlingd/src/daemon/routes_tests.rs crates/notchlingd/src/daemon/wiring_checks.rs crates/notchlingd*/src/bots_* crates/notchlingd*/src/bots/** crates/engine/src/bots/** crates/work/src/bots/** tools/guard/** tools/ci/**
tools/check.sh tools/strip_comments.py docs/goals.md docs/rules.md tools/flaky-tests.txt
""")
GOLDENS = ("**/golden/**", "**/goldens/**", "**/*_golden.json", "**/*_golden.png", "**/*_golden.txt",
           "**/*.golden")

DEFAULT_T2 = _words("""
GOVERNANCE.md ARCHITECTURE.md SECURITY.md LICENSE CHANGELOG.md docs/goals.md docs/rules.md docs/decisions/**
docs/policies/** docs/notes/** docs/architecture.md docs/agents/** docs/superpowers/** tools/guard/**
tools/agents/** tools/release/** tools/github/** tools/bots/** tools/protocol/** tools/locale/** tools/check.sh
tools/test-python.sh tools/lane.sh tools/gh-bot*.sh tools/bundle-next.sh tools/build-node.sh
tools/strip_comments.py tools/flaky-tests.txt changes/README.md protocol/** vendor/**
crates/engine/src/vault/** crates/engine/src/accounts/** crates/engine/src/install/**
crates/engine/src/consent/** crates/cluster-net/** crates/cluster/src/grant* crates/cluster/src/worker_switch*
crates/cluster/src/invite* crates/engine/src/grant_files_sys.rs crates/transcript/src/control/grant_value.rs crates/notchlingd*/src/accounts_* crates/notchlingd*/src/accounts/** crates/notchlingd*/src/vault_* crates/notchlingd*/src/vault/**
crates/notchlingd*/src/hook* crates/notchlingd*/src/hook/** crates/notchlingd*/src/install_* crates/notchlingd*/src/install/** crates/notchlingd*/src/switch* crates/notchlingd*/src/switch/**
crates/notchlingd*/src/cluster_logins* crates/notchlingd*/src/cluster/logins* crates/notchlingd*/src/cluster_join* crates/notchlingd*/src/cluster/join* crates/notchlingd*/src/cluster_invite* crates/notchlingd*/src/cluster/invite*
apps/flutter/lib/features/pairing/** locales/*/consent.ftl locales/languages.json crates/engine/src/bots/** crates/work/src/bots/**
crates/engine/src/github/** crates/engine/src/delivery/** crates/work/src/github/** crates/work/src/delivery/** crates/work/src/release/** crates/notchlingd*/src/bots_* crates/notchlingd*/src/bots/**
crates/notchlingd*/src/delivery_* crates/notchlingd*/src/delivery/** crates/app/src/welcome/updates.rs
""")

DEFAULT_T0 = ("docs/**", "!docs/local/**", "README.md", "locales/**", "crates/locale/src/generated/**")
DEFAULT_T0_NEW_ONLY = ("changes/*.md", "!changes/README.md")
DEFAULT_TESTS = _words("""
crates/*/tests/** crates/**/tests/** crates/**/*_tests.rs crates/**/*_test.rs crates/**/tests.rs crates/notchlingd*/src/op_kinds/**
apps/flutter/test/** **/*_test.dart tools/*/tests/**
""")
DEFAULT_GENERATED = ("Cargo.lock", "crates/locale/src/generated/**", "**/fixtures/**", "**/goldens/**")
DEFAULT_CAPS_T2 = frozenset(_words(
    "CAP-KEYCHAIN CAP-APPLESCRIPT CAP-DYNAMIC CAP-PTY CAP-NETWORK CAP-BINARY CAP-OBSCURE"))
DEFAULT_CAPS_T1_ACK = frozenset(_words("CAP-PROCESS CAP-FILEWRITE"))

TOP_KEYS = frozenset(_words("""
version branch main phase approvers reviewerApp authorApps deliveryAppId deliveryAppKey tiers capabilities size bugRepro checks train quarantine
sampling runners verifierAppId caps budget releaseFeed release floor
"""))
TIER_KEYS = frozenset({"t0", "t1", "t2", "t0NewOnly", "tests", "generated"})
CAPABILITY_KEYS = frozenset({"t2", "t1WithAck"})
SIZE_KEYS = {"t0Lines": "t0_lines", "t1Lines": "t1_lines", "t1Files": "t1_files", "t1Commits": "t1_commits"}

ASSERTION = re.compile("|".join((
    r"\bassert\w*!", r"\bpanic!", r"#\[should_panic", r"\bexpect(?:Later)?\s*\(", r"\bverify(?:Never)?\s*\(",
    r"\bself\.assert\w+", r"^\s*assert\b", r"\bXCTAssert\w*", r"\.toBe\b", r"\.toEqual\b", r"\bassertThat\b",
)))
RS_FN = re.compile(r"\bfn\s+(\w+)")
RS_TEST_ATTR = re.compile(r"^\s*#\[\s*(?:\w+::)*test\b")
RS_RAW_STRING = re.compile(r"(?<!\w)r(#*)\"")
DART_TEST = re.compile(
    r"\b(?:testWidgets|testGoldens|test)\s*\(\s*(['\"])((?:(?!\1).)*)\1\s*,\s*\([^()]*\)\s*(?:async\*?\s*)?\{")
PY_DEF = re.compile(r"^(\s*)(?:async\s+)?def\s+(test\w*)\s*\(")
RULE_OF = re.compile(r"^(?:T[012] )?([A-Z][A-Z0-9-]*):")

Texts = Callable[[str, str], Optional[str]]


class ConfigError(ValueError):
    pass


@dataclass(frozen=True)
class Size:
    t0_lines: int = 300
    t1_lines: int = 400
    t1_files: int = 20
    t1_commits: int = 3


@dataclass(frozen=True)
class Rules:
    t0: Tuple[str, ...]
    t0_new_only: Tuple[str, ...]
    t2: Tuple[str, ...]
    tests: Tuple[str, ...]
    generated: Tuple[str, ...]
    caps_t2: FrozenSet[str]
    caps_t1_ack: FrozenSet[str]
    size: Size
    source: str
    broken: Optional[str] = None
    t1: Tuple[str, ...] = ()
    rest_t2: bool = False


@dataclass(frozen=True)
class Reason:
    tier: str
    rule: str
    detail: str

    def __str__(self) -> str:
        return f"{self.tier} {self.rule}: {self.detail}"


@dataclass(frozen=True)
class Special:
    path: str
    kind: str


@dataclass(frozen=True)
class Verdict:
    tier: str
    reasons: List[str]
    lines: int
    files: int
    commits: int
    rules_source: str


def default_rules() -> Rules:
    return Rules(DEFAULT_T0, DEFAULT_T0_NEW_ONLY, DEFAULT_T2, DEFAULT_TESTS, DEFAULT_GENERATED,
                 DEFAULT_CAPS_T2, DEFAULT_CAPS_T1_ACK, Size(), BUILT_IN)


def _object(value: object, where: str, allowed: Iterable[str]) -> Dict[str, object]:
    if not isinstance(value, dict):
        raise ConfigError(f"{where} must be an object")
    unknown = sorted(set(value) - set(allowed))
    if unknown:
        raise ConfigError(f"unknown key in {where}: {unknown[0]}")
    return value


def _strings(value: object, where: str) -> Tuple[str, ...]:
    if not isinstance(value, list) or not all(isinstance(x, str) for x in value):
        raise ConfigError(f"{where} must be a list of strings")
    return tuple(value)


def _count(value: object, where: str) -> int:
    if isinstance(value, bool) or not isinstance(value, int) or value < 0:
        raise ConfigError(f"{where} must be a non-negative integer")
    return value


def parse_rules(text: str, source: str) -> Rules:
    try:
        data = json.loads(text)
    except ValueError as e:
        raise ConfigError(f"{CONFIG_PATH} is not valid JSON ({e.__class__.__name__})")
    top = _object(data, CONFIG_PATH, TOP_KEYS)
    version = top.get("version", 1)
    if isinstance(version, bool) or version != 1:
        raise ConfigError("version must be 1")
    rules = default_rules()
    tiers = _object(top.get("tiers", {}), "tiers", TIER_KEYS)
    caps = _object(top.get("capabilities", {}), "capabilities", CAPABILITY_KEYS)
    sizes = _object(top.get("size", {}), "size", SIZE_KEYS)
    lists = {k: _strings(v, f"tiers.{k}") for k, v in tiers.items()}
    if any(g.startswith("!") for g in lists.get("t2", ())):
        raise ConfigError("tiers.t2 cannot negate a glob")
    rules = replace(
        rules,
        t0=lists.get("t0", rules.t0),
        t0_new_only=lists.get("t0NewOnly", rules.t0_new_only),
        t1=lists.get("t1", ()),
        rest_t2="**" in lists.get("t2", ()),
        t2=rules.t2 + tuple(g for g in dict.fromkeys(lists.get("t2", ())) if g not in rules.t2 and g != "**"),
        tests=lists.get("tests", rules.tests),
        generated=lists.get("generated", rules.generated),
        source=source,
    )
    caps_t2 = rules.caps_t2 | frozenset(_strings(caps.get("t2", []), "capabilities.t2"))
    ack = frozenset(_strings(caps["t1WithAck"], "capabilities.t1WithAck")) if "t1WithAck" in caps \
        else rules.caps_t1_ack
    limits = {SIZE_KEYS[k]: min(_count(v, f"size.{k}"), getattr(rules.size, SIZE_KEYS[k])) for k, v in sizes.items()}
    return replace(rules, caps_t2=caps_t2, caps_t1_ack=ack - caps_t2, size=replace(rules.size, **limits))


def _broken(ref: str, message: str) -> Rules:
    return replace(default_rules(), source=ref, broken=message)


def _run(repo: Path, *args: str) -> "subprocess.CompletedProcess[bytes]":
    return subprocess.run(["git", "-C", str(repo), *args], capture_output=True, timeout=60)


def load_rules(repo: Path, ref: Optional[str]) -> Rules:
    if ref is None:
        return default_rules()
    if not ref or ref.startswith("-"):
        return _broken(ref or "", f"cannot read rules from ref {ref!r}")
    try:
        if _run(repo, "rev-parse", "--verify", "--quiet", f"{ref}^{{commit}}").returncode != 0:
            return _broken(ref, f"cannot resolve ref {ref}")
        listing = _run(repo, "ls-tree", "-z", ref, "--", CONFIG_PATH)
        if listing.returncode != 0:
            return _broken(ref, f"cannot list {CONFIG_PATH} at {ref}")
        if not listing.stdout:
            return replace(default_rules(), source=ref)
        shown = _run(repo, "show", f"{ref}:{CONFIG_PATH}")
        if shown.returncode != 0:
            return _broken(ref, f"cannot read {CONFIG_PATH} at {ref}")
        return parse_rules(shown.stdout.decode("utf-8", errors="replace"), ref)
    except ConfigError as e:
        return _broken(ref, str(e))
    except (OSError, subprocess.SubprocessError) as e:
        return _broken(ref, f"cannot read {CONFIG_PATH} at {ref} ({e.__class__.__name__})")


@functools.lru_cache(maxsize=None)
def _rx(glob: str) -> Pattern[str]:
    return glob_regex(glob)


def _ordered(globs: Sequence[str], path: str) -> bool:
    inside = False
    for g in globs:
        negate = g.startswith("!")
        if _rx(g[1:] if negate else g).match(path):
            inside = not negate
    return inside


def _any_folded(globs: Sequence[str], path: str) -> bool:
    folded = fold(path)
    return any(_rx(fold(g)).match(folded) for g in globs if not g.startswith("!"))


def is_test(path: str, rules: Rules) -> bool:
    return _ordered(rules.tests, path) or weakening._is_test(path)


def _is_assertion(line: str) -> bool:
    return ASSERTION.search(line) is not None


def _skip_quoted(text: str, i: int, quote: str, triple: bool) -> int:
    n = len(text)
    if triple and text.startswith(quote * 3, i):
        j = text.find(quote * 3, i + 3)
        return n if j < 0 else j + 3
    j = i + 1
    while j < n:
        if text[j] == "\\":
            j += 2
        elif text[j] == quote:
            return j + 1
        else:
            j += 1
    return n


def _skip_rust_char(text: str, i: int) -> int:
    if text.startswith("\\", i + 1):
        j = text.find("'", i + 3)
        return len(text) if j < 0 else j + 1
    if text.startswith("'", i + 2):
        return i + 3
    return i + 1


def _match_brace(text: str, open_at: int, dart: bool) -> int:
    n = len(text)
    depth, i = 0, open_at
    while i < n:
        ch = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            i = n if j < 0 else j
            continue
        if text.startswith("/*", i):
            j = text.find("*/", i + 2)
            i = n if j < 0 else j + 2
            continue
        if ch == '"' or (ch == "'" and dart):
            i = _skip_quoted(text, i, ch, dart)
            continue
        if ch == "'":
            i = _skip_rust_char(text, i)
            continue
        if ch == "r" and not dart:
            raw = RS_RAW_STRING.match(text, i)
            if raw:
                end = text.find('"' + raw.group(1), raw.end())
                i = n if end < 0 else end + 1 + len(raw.group(1))
                continue
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return i
        i += 1
    return n


def _rust_body_open(text: str, pos: int) -> Optional[int]:
    depth = 0
    for i in range(pos, len(text)):
        ch = text[i]
        if ch in "([":
            depth += 1
        elif ch in ")]":
            depth -= 1
        elif ch == "{" and depth <= 0:
            return i
        elif ch == ";" and depth <= 0:
            return None
    return None


def _count_assertions(body: str) -> int:
    return sum(1 for line in body.split("\n") if _is_assertion(line))


def _unique(name: str, seen: Counter) -> str:
    seen[name] += 1
    return name if seen[name] == 1 else f"{name}#{seen[name]}"


def _rust_functions(text: str) -> Dict[str, int]:
    lines = text.split("\n")
    starts, at = [], 0
    for line in lines:
        starts.append(at)
        at += len(line) + 1
    out: Dict[str, int] = {}
    seen: Counter = Counter()
    for m in RS_FN.finditer(text):
        row = bisect.bisect_right(starts, m.start()) - 1
        if not any(RS_TEST_ATTR.match(lines[r]) for r in range(max(0, row - 3), row + 1)):
            continue
        open_at = _rust_body_open(text, m.end())
        if open_at is None:
            continue
        end = _match_brace(text, open_at, False)
        out[_unique(m.group(1), seen)] = _count_assertions(text[open_at + 1:end])
    return out


def _dart_functions(text: str) -> Dict[str, int]:
    out: Dict[str, int] = {}
    seen: Counter = Counter()
    for m in DART_TEST.finditer(text):
        open_at = m.end() - 1
        end = _match_brace(text, open_at, True)
        out[_unique(m.group(2), seen)] = _count_assertions(text[open_at + 1:end])
    return out


def _python_functions(text: str) -> Dict[str, int]:
    lines = text.split("\n")
    out: Dict[str, int] = {}
    seen: Counter = Counter()
    for i, line in enumerate(lines):
        m = PY_DEF.match(line)
        if not m:
            continue
        indent = len(m.group(1))
        head = i
        while head < min(len(lines), i + 20) and not lines[head].split("#")[0].rstrip().endswith(":"):
            head += 1
        count, k = 0, head + 1
        while k < len(lines):
            row = lines[k]
            if row.strip() and len(row) - len(row.lstrip()) <= indent:
                break
            if _is_assertion(row):
                count += 1
            k += 1
        out[_unique(m.group(2), seen)] = count
    return out


def test_functions(path: str, text: str) -> Dict[str, int]:
    ext = os.path.splitext(path)[1].lower()
    if ext == ".rs":
        return _rust_functions(text)
    if ext == ".dart":
        return _dart_functions(text)
    if ext == ".py":
        return _python_functions(text)
    return {}


test_functions.__test__ = False


def _emptied_functions(c: Change, texts: Texts) -> List[str]:
    before = texts("base", c.old_path or c.path)
    after = texts("head", c.path)
    if before is None or after is None:
        return []
    old, new = test_functions(c.path, before), test_functions(c.path, after)
    return [name for name, count in old.items() if count >= 1 and new.get(name) == 0]


def _test_edit(c: Change, texts: Optional[Texts]) -> List[Reason]:
    if c.status == "D":
        return [Reason(T2, "WEAK-ASSERT-REMOVED", f"{c.path} deleted")]
    added = sum(1 for _, text in c.added if _is_assertion(text))
    removed = sum(1 for text in c.removed if _is_assertion(text))
    if added < removed:
        return [Reason(T2, "WEAK-ASSERT-REMOVED", f"{c.path}: assertion lines {removed} -> {added}")]
    if texts is not None:
        gone = _emptied_functions(c, texts)
        if gone:
            return [Reason(T2, "WEAK-ASSERT-REMOVED", f"{c.path}: test fn {name} has no assertion left")
                    for name in gone]
    return [Reason(T1, "TEST-EDIT", c.path)]


def _ends(c: Change) -> List[str]:
    return [c.path] + ([c.old_path] if c.old_path else [])


def _new_test_or_note(c: Change, rules: Rules) -> bool:
    return c.status == "A" and (_ordered(rules.t0_new_only, c.path) or is_test(c.path, rules))


def _change_reasons(c: Change, rules: Rules, texts: Optional[Texts]) -> List[Reason]:
    ends = _ends(c)
    out: List[Reason] = []
    for end in ends:
        if _any_folded(FLOOR, end):
            out.append(Reason(T2, "FLOOR", end))
        elif _any_folded(rules.t2, end):
            out.append(Reason(T2, "T2-PATH", end))
    if out:
        return out
    if c.status != "A" and any(_any_folded(GOLDENS, end) for end in ends):
        return [Reason(T2, "GOLDEN-REWRITE", c.path)]
    if c.binary and os.path.splitext(c.path)[1].lower() not in ASSET_EXTS:
        return [Reason(T2, "BINARY", c.path)]
    if all(_ordered(rules.t0, end) for end in ends):
        if any(is_test(end, rules) for end in ends) and c.status != "A":
            return [r for r in _test_edit(c, texts) if r.tier == T2]
        return []
    if rules.t1 and all(_ordered(rules.t1, end) for end in ends):
        return [Reason(T1, "T1-PATH", c.path)]
    if rules.rest_t2:
        return [Reason(T2, "T2-REST", c.path)]
    if _new_test_or_note(c, rules):
        return []
    if any(is_test(end, rules) for end in ends):
        return _test_edit(c, texts)
    return [Reason(T1, "CODE", c.path)]


def _where(t: capability.Trip) -> str:
    return f"{t.path}:{t.line}" if t.line else t.path


def _capability_reasons(changes: List[Change], rules: Rules) -> List[Reason]:
    out: List[Reason] = []
    for t in capability.scan(changes):
        detail = f"{_where(t)} {t.text}".rstrip()
        if t.rule in rules.caps_t2:
            out.append(Reason(T2, t.rule, detail))
        elif t.rule in rules.caps_t1_ack:
            out.append(Reason(T1, t.rule, f"{detail} (needs acknowledgement)"))
        else:
            out.append(Reason(T2, t.rule, detail))
    return out


def _weakening_reasons(changes: List[Change]) -> List[Reason]:
    return [Reason(T2, t.rule, f"{_where(t)} {t.text}".rstrip())
            for t in weakening.scan(changes) if t.rule != WEAK_EDIT_RULE]


def _guard_reason(text: str) -> Reason:
    rule, sep, rest = text.partition(":")
    if not sep or not rule.strip() or " " in rule.strip():
        return Reason(T2, "GUARD", text)
    return Reason(T2, rule.strip(), rest.strip())


def _size(changes: List[Change], rules: Rules) -> Tuple[int, int]:
    lines = files = 0
    for c in changes:
        if _ordered(rules.generated, c.path) or _new_test_or_note(c, rules):
            continue
        lines += len(c.added) + len(c.removed)
        files += 1
    return lines, files


def _tier_of(found: Sequence[Reason]) -> str:
    return max((r.tier for r in found), key=lambda t: ORDER[t], default=T0)


def _final_reasons(found: Sequence[Reason], final: str) -> List[str]:
    out: List[str] = []
    seen = set()
    per_rule: Counter = Counter()
    overflow: Dict[str, int] = {}
    for r in found:
        text = str(r)
        if r.tier != final or text in seen:
            continue
        seen.add(text)
        per_rule[r.rule] += 1
        if per_rule[r.rule] > MAX_PER_RULE:
            overflow[r.rule] = overflow.get(r.rule, 0) + 1
        else:
            out.append(text)
    out += [str(Reason(final, rule, f"(+{n} more)")) for rule, n in overflow.items()]
    return out


def classify(changes: Iterable[Change], rules: Rules, commits: int = 1, merges: int = 0,
             specials: Iterable[Special] = (), guard_reasons: Iterable[str] = (),
             texts: Optional[Texts] = None) -> Verdict:
    items = list(changes)
    lines, files = _size(items, rules)
    if rules.broken:
        return Verdict(T2, [str(Reason(T2, "DELIVERY-CONFIG", rules.broken))], lines, files, commits, rules.source)
    found: List[Reason] = []
    for c in items:
        found += _change_reasons(c, rules, texts)
    found += _capability_reasons(items, rules)
    found += _weakening_reasons(items)
    found += [Reason(T2, f"SPECIAL-{s.kind.upper()}", s.path) for s in specials]
    found += [_guard_reason(text) for text in guard_reasons]
    size = rules.size
    if _tier_of(found) == T0 and lines > size.t0_lines:
        found.append(Reason(T1, "SIZE", f"T0 change of {lines} lines (over {size.t0_lines})"))
    if _tier_of(found) == T1 and (lines > size.t1_lines or files > size.t1_files):
        found.append(Reason(T2, "SIZE", f"{lines} lines, {files} files "
                                        f"(over {size.t1_lines} lines or {size.t1_files} files)"))
    if commits > size.t1_commits:
        found.append(Reason(T2, "COMMITS", f"{commits} commits"))
    if merges > 0:
        found.append(Reason(T2, "COMMITS", "a merge commit inside the branch"))
    final = _tier_of(found)
    if final == T0:
        reasons = [f"only T0 paths and new tests ({lines} lines)" if items else "no changes"]
    else:
        reasons = _final_reasons(found, final)
    return Verdict(final, reasons, lines, files, commits, rules.source)


def _git(repo: Path, *args: str) -> str:
    out = subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True)
    return out.stdout.decode("utf-8", errors="replace")


def _blob(repo: Path, sha: str, path: str) -> Optional[str]:
    r = subprocess.run(["git", "-C", str(repo), "show", f"{sha}:{path}"], capture_output=True)
    return r.stdout.decode("utf-8", errors="replace") if r.returncode == 0 else None


def special_changes(repo: Path, base: str, head: str) -> List[Special]:
    fields = _git(repo, "diff", "-M", "--raw", "-z", f"{base}...{head}").split("\0")
    out: List[Special] = []
    i = 0
    while i < len(fields):
        meta = fields[i][1:].split() if fields[i].startswith(":") else []
        if len(meta) < 5:
            i += 1
            continue
        old_mode, new_mode, status = meta[0], meta[1], meta[4]
        step = 3 if status[:1] in ("R", "C") else 2
        if i + step - 1 >= len(fields):
            break
        path = fields[i + step - 1]
        i += step
        if "120000" in (old_mode, new_mode):
            out.append(Special(path, "symlink"))
        elif "160000" in (old_mode, new_mode):
            out.append(Special(path, "submodule"))
        elif status[:1] not in ("A", "D") and "000000" not in (old_mode, new_mode) and old_mode != new_mode:
            out.append(Special(path, "mode"))
    return out


def commit_counts(repo: Path, base: str, head: str) -> Tuple[int, int]:
    total = int(_git(repo, "rev-list", "--count", f"{base}..{head}").strip())
    merges = int(_git(repo, "rev-list", "--merges", "--count", f"{base}..{head}").strip())
    return total, merges


def assess(repo: Path, base: str, head: str, rules: Rules, changes: Optional[List[Change]] = None,
           commits: Optional[int] = None, merges: Optional[int] = None,
           guard_reasons: Optional[List[str]] = None) -> Verdict:
    from guard import gate
    from guard.changes import diff

    repo = Path(repo)
    found = list(changes) if changes is not None else diff(repo, base, head)
    if guard_reasons is None:
        guard_reasons = gate.tier_guard_reasons(repo, base, head, found)
    specials = special_changes(repo, base, head)
    if commits is None or merges is None:
        counted = commit_counts(repo, base, head)
        commits = counted[0] if commits is None else commits
        merges = counted[1] if merges is None else merges
    fork: Dict[str, str] = {}

    def texts(side: str, path: str) -> Optional[str]:
        if side == "head":
            return _blob(repo, head, path)
        if "sha" not in fork:
            fork["sha"] = _git(repo, "merge-base", base, head).strip()
        return _blob(repo, fork["sha"], path)

    return classify(found, rules, commits, merges, specials, guard_reasons, texts)


def rule_of(reason: str) -> str:
    m = RULE_OF.match(reason)
    return m.group(1) if m else "OTHER"


def summary_suffix(v: Verdict) -> str:
    return f" · tier {v.tier} (shadow)"


def status_description(v: Verdict) -> str:
    head = f"{v.tier} (shadow)"
    if not v.reasons:
        return head
    first = v.reasons[0]
    if first.startswith(v.tier + " "):
        first = first[len(v.tier) + 1:]
    more = f" (+{len(v.reasons) - 1} more)" if len(v.reasons) > 1 else ""
    room = STATUS_MAX - len(head) - len(": ") - len(more)
    if len(first) > room:
        first = first[:room - 1] + "…"
    return f"{head}: {first}{more}"


def to_json(v: Verdict) -> Dict[str, object]:
    return {"tier": v.tier, "reasons": list(v.reasons), "lines": v.lines, "files": v.files,
            "commits": v.commits, "rulesSource": v.rules_source, "shadow": True}
