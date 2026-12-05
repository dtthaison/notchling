from __future__ import annotations

import json
import subprocess
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path
from typing import Dict, List, Optional, Tuple

from guard import gate, tier
from guard.changes import diff
from guard.zones import Zones, load as load_zones

SMALL_LINES = 400
TOP_RULES = 12
DEFAULT_COUNT = 100
WORKERS = 8
MAX_FILES = 600
ERROR = "error"
TIERS = (tier.T0, tier.T1, tier.T2)
ZONES_FILE = "tools/guard/zones.json"


@dataclass(frozen=True)
class Row:
    sha: str
    subject: str
    tier: str
    lines: int
    files: int
    reasons: Tuple[str, ...]
    protected: bool
    error: Optional[str] = None


def history(repo: Path, ref: str, count: Optional[int], since: Optional[str]) -> List[Tuple[str, str, str]]:
    if ref.startswith("-"):
        raise ValueError(f"bad ref {ref!r}")
    args = ["git", "-C", str(repo), "log", "--first-parent", "--format=%H%x1f%P%x1f%s"]
    if since:
        if since.startswith("-"):
            raise ValueError(f"bad date {since!r}")
        args.append(f"--since={since}")
    else:
        args += ["-n", str(count or DEFAULT_COUNT)]
    args.append(ref)
    out = subprocess.run(args, check=True, capture_output=True).stdout.decode("utf-8", errors="replace")
    found: List[Tuple[str, str, str]] = []
    for line in out.splitlines():
        sha, _, rest = line.partition("\x1f")
        parents, _, subject = rest.partition("\x1f")
        first = parents.split()
        if sha and first:
            found.append((sha, first[0], subject))
    return found


def _zones(repo: Path) -> Optional[Zones]:
    try:
        return load_zones(repo / ZONES_FILE)
    except (OSError, ValueError, KeyError):
        return None


def assess_commit(repo: Path, sha: str, parent: str, subject: str, rules: tier.Rules,
                  zones: Optional[Zones]) -> Row:
    try:
        names = subprocess.run(["git", "-C", str(repo), "diff", "--name-only", "--no-renames", parent, sha],
                               check=True, capture_output=True).stdout.count(b"\n")
        if names > MAX_FILES and not rules.broken:
            reason = f"T2 SIZE: {names} files (over {rules.size.t1_files}; not read, over {MAX_FILES})"
            return Row(sha, subject, tier.T2, 0, names, (reason,), True)
        changes = diff(repo, parent, sha)
        guard = gate.tier_guard_reasons(repo, parent, sha, changes)
        verdict = tier.assess(repo, parent, sha, rules, changes, commits=1, merges=0, guard_reasons=guard)
        protected = bool(gate.needs_maintainer(changes, zones)) if zones is not None else False
        protected = protected or bool(guard)
        return Row(sha, subject, verdict.tier, verdict.lines, verdict.files, tuple(verdict.reasons), protected)
    except Exception as e:
        return Row(sha, subject, ERROR, 0, 0, (), False, f"{e.__class__.__name__}: {str(e)[:200]}")


def replay(repo: Path, ref: str, count: Optional[int], since: Optional[str], rules: tier.Rules) -> List[Row]:
    zones = _zones(repo)
    steps = history(repo, ref, count, since)
    with ThreadPoolExecutor(max_workers=WORKERS) as pool:
        return list(pool.map(lambda step: assess_commit(repo, step[0], step[1], step[2], rules, zones), steps))


def _mix(rows: List[Row], with_errors: bool) -> Dict[str, int]:
    counts = Counter(r.tier for r in rows)
    keys = TIERS + ((ERROR,) if with_errors else ())
    return {k: counts.get(k, 0) for k in keys}


def build(rows: List[Row], ref: str, rules: tier.Rules) -> Dict[str, object]:
    assessed = [r for r in rows if r.tier != ERROR]
    small = [r for r in assessed if r.lines <= SMALL_LINES]
    t2 = [r for r in assessed if r.tier == tier.T2]
    by_rule: Counter = Counter()
    for r in t2:
        by_rule.update({tier.rule_of(x) for x in r.reasons})
    only_size = sum(1 for r in t2 if r.reasons and all(tier.rule_of(x) == "SIZE" for x in r.reasons))
    return {
        "ref": ref,
        "rulesSource": rules.source,
        "commits": len(rows),
        "mixAll": _mix(rows, True),
        "smallLines": SMALL_LINES,
        "smallCommits": len(small),
        "mixSmall": _mix(small, False),
        "gateProtects": sum(1 for r in assessed if r.protected),
        "gateTotal": len(assessed),
        "t2Rules": [{"rule": rule, "count": n} for rule, n in by_rule.most_common(TOP_RULES)],
        "t2OnlyBySize": only_size,
        "errors": [{"sha": r.sha, "error": r.error} for r in rows if r.tier == ERROR],
    }


def _percent(n: int, total: int) -> str:
    return f"{(100.0 * n / total) if total else 0.0:5.1f}%"


def _table(title: str, mix: Dict[str, int], total: int) -> List[str]:
    out = [f"{title} ({total})"]
    for key, n in mix.items():
        if key == ERROR and not n:
            continue
        out.append(f"  {key:<6}{n:>5}  {_percent(n, total)}")
    return out


def render(report: Dict[str, object]) -> List[str]:
    mix_all = report["mixAll"]
    assert isinstance(mix_all, dict)
    total = int(report["commits"])
    out = [f"{total} first-parent commits on {report['ref']} (rules: {report['rulesSource']})", ""]
    out += _table("all commits", mix_all, total)
    out += [""] + _table(f"commits of at most {report['smallLines']} lines", report["mixSmall"],
                         int(report["smallCommits"]))
    out += ["", f"today's gate protects {report['gateProtects']} of {report['gateTotal']}", "",
            "T2 reasons by rule"]
    rules = report["t2Rules"]
    assert isinstance(rules, list)
    out += [f"  {r['rule']:<24}{r['count']:>5}" for r in rules] or ["  none"]
    out += ["", f"T2 only by size: {report['t2OnlyBySize']}"]
    errors = report["errors"]
    assert isinstance(errors, list)
    for e in errors:
        out.append(f"error {e['sha'][:8]}: {e['error']}")
    return out


def list_line(r: Row) -> str:
    return f"{r.sha[:8]} {r.tier} {r.lines} {r.files} {r.subject}"


def main(repo: Path, ref: str, count: Optional[int], since: Optional[str], rules_ref: Optional[str],
         as_json: bool, listing: bool) -> int:
    repo = Path(repo)
    rules = tier.load_rules(repo, rules_ref)
    rows = replay(repo, ref, count, since, rules)
    if listing and not as_json:
        for r in rows:
            print(list_line(r))
        return 0
    report = build(rows, ref, rules)
    if listing:
        report["list"] = [{"sha": r.sha, "tier": r.tier, "lines": r.lines, "files": r.files,
                           "subject": r.subject} for r in rows]
    if as_json:
        print(json.dumps(report))
    else:
        print("\n".join(render(report)))
    return 0
