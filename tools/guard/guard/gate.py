from __future__ import annotations

import json
import re
import subprocess
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Dict, Iterable, List, Optional, Set, Tuple

from guard import capability, lint, schema, tier, weakening
from guard.changes import Change
from guard.zones import Zones, case_shadowed, fold, protected_paths

MAINTAINERS = frozenset({"dtthaison"})
STATUS_CONTEXT = "maintainer-gate"
TIER_CONTEXT = "delivery-tier"
SUMMARY_MAX = 140
PROVIDER_FILES = (
    "crates/engine/src/contract/gaps.json",
    "crates/engine/src/contract/unwired.json",
)
CHAIN_LIMIT = 500
COMMIT_SHA = re.compile(r"[0-9a-f]{40}(?:[0-9a-f]{24})?\Z")


@dataclass(frozen=True)
class Decision:
    passed: bool
    summary: str
    details: List[str] = field(default_factory=list)


def needs_maintainer(changes: List[Change], zones: Zones) -> List[str]:
    reasons = [f"ZONE: {p}" for p in protected_paths(changes, zones)]
    reasons += [f"CASE-COLLISION: {p} vs a protected path" for p in case_shadowed(changes, zones)]
    reasons += schema.scan(changes)
    for t in capability.scan(changes) + weakening.scan(changes):
        where = f"{t.path}:{t.line}" if t.line else t.path
        reasons.append(f"{t.rule}: {where} {t.text}".rstrip())
    return reasons


def added_paths(changes: List[Change]) -> List[str]:
    return [c.path for c in changes if c.status in ("A", "R")]


def case_collisions(added: Iterable[str], tree: Iterable[str]) -> List[str]:
    names: Dict[str, Set[Tuple[str, bool]]] = {}
    for path in tree:
        parts = path.split("/")
        for i in range(1, len(parts)):
            name = "/".join(parts[:i])
            names.setdefault(fold(name), set()).add((name, True))
        names.setdefault(fold(path), set()).add((path, False))

    def clash(name: str) -> Optional[str]:
        others = sorted(n + ("/" if is_dir else "") for n, is_dir in names.get(fold(name), ()) if n != name)
        return others[0] if others else None

    out: List[str] = []
    for path in added:
        parts = path.split("/")
        for i in range(1, len(parts) + 1):
            other = clash("/".join(parts[:i]))
            if other:
                out.append(f"CASE-COLLISION: {path} vs {other}")
                break
    return out


def _tree(repo: Path, sha: str) -> List[str]:
    raw = subprocess.run(["git", "-C", str(repo), "ls-tree", "-r", "--name-only", "-z", sha],
                         check=True, capture_output=True).stdout
    return [p for p in raw.decode("utf-8", errors="replace").split("\0") if p]


def collision_reasons(repo: Path, base: str, head: str, changes: List[Change]) -> List[str]:
    added = added_paths(changes)
    if not added:
        return []
    return case_collisions(added, _tree(repo, base) + _tree(repo, head))


def _show(repo: Path, sha: str, path: Path) -> Optional[str]:
    r = subprocess.run(["git", "-C", str(repo), "show", f"{sha}:{path.as_posix()}"],
                       capture_output=True)
    return r.stdout.decode("utf-8", errors="replace") if r.returncode == 0 else None


def _entries(text: Optional[str]) -> Counter:
    if text is None:
        return Counter()
    try:
        entries = json.loads(text)["entries"]
    except (ValueError, KeyError, TypeError) as e:
        raise ValueError(f"not a baseline ({e.__class__.__name__})")
    if not isinstance(entries, list) or not all(isinstance(e, str) for e in entries):
        raise ValueError("entries is not a list of strings")
    return Counter(entries)


def _growth_reasons(repo: Path, base: str, head: str, path: Path, rule: str) -> List[str]:
    try:
        after = _entries(_show(repo, head, path))
    except ValueError as e:
        return [f"{rule}: {path} at the head is unreadable: {e}"]
    try:
        before = _entries(_show(repo, base, path))
    except ValueError:
        before = Counter()
    added = sorted((after - before).elements())
    if not added:
        return []
    shown = "; ".join(a if len(a) <= 100 else a[:99] + "…" for a in added[:3])
    more = f" (+{len(added) - 3} more)" if len(added) > 3 else ""
    return [f"{rule}: {path} grew by {len(added)} entries, it can only shrink: {shown}{more}"]


def baseline_reasons(repo: Path, base: str, head: str) -> List[str]:
    return _growth_reasons(repo, base, head, lint.BASELINE, "GUARD-BASELINE")


def _provider_gap_groups(repo: Path, base: str, head: str) -> List[Tuple[List[str], List[str]]]:
    return [(_growth_reasons(repo, base, head, Path(p), "GUARD-PROVIDER-GAPS"), [p]) for p in PROVIDER_FILES]


def provider_gap_reasons(repo: Path, base: str, head: str) -> List[str]:
    return [r for found, _ in _provider_gap_groups(repo, base, head) for r in found]


def agent_path_reasons(repo: Path, base: str, head: str) -> List[str]:
    from guard import agentpaths

    return agentpaths.growth_reasons(repo, base, head)


def preview_reasons(repo: Path, base: str, head: str) -> List[str]:
    from guard import preview

    return preview.reasons(repo, base, head)


def checkin_groups(repo: Path, base: str, head: str) -> List[Tuple[List[str], List[str]]]:
    from guard import agentpaths, preview

    groups = [(baseline_reasons(repo, base, head), [lint.BASELINE.as_posix()])]
    groups += _provider_gap_groups(repo, base, head)
    groups.append((agent_path_reasons(repo, base, head), [agentpaths.GOLDEN.as_posix()]))
    found = preview_reasons(repo, base, head)
    inputs = [preview.GAPS.as_posix()] + (preview.fragments(repo, base, head) if found else [])
    groups.append((found, inputs))
    return groups


def checkin_reasons(repo: Path, base: str, head: str) -> List[str]:
    return [r for reasons, _ in checkin_groups(repo, base, head) for r in reasons]


def tier_guard_reasons(repo: Path, base: str, head: str, changes: List[Change]) -> List[str]:
    return (collision_reasons(repo, base, head, changes) + schema.scan(changes)
            + checkin_reasons(repo, base, head))


def latest_approvals(reviews: List[Dict], maintainers: frozenset) -> List[Dict]:
    latest: Dict[str, Dict] = {}
    for r in sorted(reviews, key=lambda r: r.get("submitted_at") or ""):
        login = (r.get("user") or {}).get("login")
        if login in maintainers and r.get("state") in ("APPROVED", "CHANGES_REQUESTED", "DISMISSED"):
            latest[login] = r
    return [r for r in latest.values() if r["state"] == "APPROVED"]


def approved_head(reviews: List[Dict], head_sha: str, maintainers: frozenset) -> bool:
    return any(r.get("commit_id") == head_sha for r in latest_approvals(reviews, maintainers))


def approval_commits(reviews: List[Dict], maintainers: frozenset) -> List[str]:
    out: List[str] = []
    for r in latest_approvals(reviews, maintainers):
        sha = r.get("commit_id")
        if isinstance(sha, str) and COMMIT_SHA.match(sha) and sha not in out:
            out.append(sha)
    return out


def flagged_paths(changes: List[Change], zones: Zones) -> Optional[Set[str]]:
    out: Set[str] = set()
    attributed: Set[str] = set()
    for c in changes:
        found = needs_maintainer([c], zones)
        if found:
            attributed.update(found)
            out.update([c.path] + ([c.old_path] if c.old_path else []))
    if not set(needs_maintainer(changes, zones)) <= attributed:
        return None
    return out


def guarded_paths(changes: List[Change], zones: Zones,
                  groups: List[Tuple[List[str], List[str]]]) -> Optional[Set[str]]:
    out = flagged_paths(changes, zones)
    if out is None:
        return None
    for reasons, inputs in groups:
        if reasons:
            out.update(inputs)
    return out


def _git_out(repo: Path, *args: str) -> str:
    return subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True,
                          text=True).stdout.strip()


def _blobs(repo: Path, sha: str) -> Dict[str, str]:
    raw = subprocess.run(["git", "-C", str(repo), "ls-tree", "-r", "-z", "--full-tree", sha],
                         check=True, capture_output=True).stdout.decode("utf-8", errors="replace")
    out: Dict[str, str] = {}
    for entry in raw.split("\0"):
        if not entry:
            continue
        meta, path = entry.split("\t", 1)
        mode, _, oid = meta.split(" ")
        out[path] = f"unclear in {sha}" if path in out else f"{mode} {oid}"
    return out


def _run(repo: Path, *args: str, check: bool = True) -> subprocess.CompletedProcess:
    return subprocess.run(["git", "--literal-pathspecs", "-C", str(repo), *args], check=check, capture_output=True)


Trees = Tuple[Dict[str, str], Dict[str, str], Dict[str, str], Dict[str, str]]


def _first_parent_chain(repo: Path, head: str, approved: str) -> Optional[List[List[str]]]:
    raw = _run(repo, "rev-list", "--first-parent", "--parents", f"--max-count={CHAIN_LIMIT}", head).stdout
    chain: List[List[str]] = []
    for line in raw.decode("ascii", errors="replace").splitlines():
        sha, *parents = line.split()
        if sha == approved:
            return chain
        chain.append([sha] + parents)
    return None


def _touched(repo: Path, sha: str) -> Set[str]:
    raw = _run(repo, "diff-tree", "--no-commit-id", "--name-only", "-r", "-z", "--no-renames", "--root", sha).stdout
    return {fold(p) for p in raw.decode("utf-8", errors="replace").split("\0") if p}


def _default_line(repo: Path, default: str) -> Set[str]:
    raw = _run(repo, "rev-list", "--first-parent", default).stdout
    return set(raw.decode("ascii", errors="replace").split())


def _plain_main_merge(repo: Path, line: Set[str], merge: str, p1: str, p2: str) -> bool:
    if p2 not in line:
        return False
    result = _run(repo, "merge-tree", "--write-tree", p1, p2, check=False)
    if result.returncode != 0:
        return False
    lines = result.stdout.decode("ascii", errors="replace").splitlines()
    clean = lines[0].strip() if lines else ""
    return bool(COMMIT_SHA.match(clean)) and clean == _git_out(repo, "rev-parse", f"{merge}^{{tree}}")


MODE_LINES = ("old mode ", "new mode ", "new file mode ", "deleted file mode ")
HUNK_HEADER = re.compile(r"^@@ -\S+ \+\S+ @@ ?(.*)$")


def _own_changes(repo: Path, old: str, new: str, path: str) -> Optional[Tuple[Tuple[str, ...], Tuple[str, ...]]]:
    out = _run(repo, "diff", "--no-renames", "--no-ext-diff", "--no-textconv", "--no-color", "--unified=3",
               old, new, "--", path).stdout.decode("utf-8", errors="replace")
    lines = out.split("\n")
    first = next((i for i, line in enumerate(lines) if line.startswith("@@")), len(lines))
    header = lines[:first]
    if any(line.startswith("Binary files ") or line.startswith("GIT binary patch") for line in header):
        return None
    modes = tuple(line for line in header if line.startswith(MODE_LINES))
    if not modes and first == len(lines):
        return None
    body: List[str] = []
    for line in lines[first:]:
        m = HUNK_HEADER.match(line)
        body.append("@@ " + m.group(1) if m else line)
    return modes, tuple(body)


def _mode(entry: Optional[str]) -> Optional[str]:
    return entry.split(" ", 1)[0] if entry else None


def _same_own_changes(repo: Path, paths: Set[str], shas: Tuple[str, str, str, str], trees: Trees) -> bool:
    now_base, now_head, was_base, was_head = shas
    nb, nh, wb, wh = trees
    for p in paths:
        entries = (nb.get(p), nh.get(p), wb.get(p), wh.get(p))
        if any(e is not None and e.startswith("unclear") for e in entries):
            return False
        if (_mode(entries[0]), _mode(entries[1])) != (_mode(entries[2]), _mode(entries[3])):
            return False
        if (entries[0], entries[1]) == (entries[2], entries[3]):
            continue
        now = _own_changes(repo, now_base, now_head, p)
        was = _own_changes(repo, was_base, was_head, p)
        if now is None or was is None or now != was:
            return False
    return True


def _single_merge_base(repo: Path, one: str, two: str) -> bool:
    return len(_git_out(repo, "merge-base", "--all", one, two).split()) == 1


def _carried_over_main_merges(repo: Path, base: str, head: str, approved: str, paths: Set[str],
                              shas: Tuple[str, str, str, str], trees: Trees, default: Optional[str],
                              clean_commit: Optional[Callable[[str, str], bool]]) -> bool:
    if not default:
        return False
    now_base, _, was_base, _ = shas
    if _run(repo, "merge-base", "--is-ancestor", was_base, now_base, check=False).returncode != 0:
        return False
    chain = _first_parent_chain(repo, head, approved)
    if not chain:
        return False
    line = _default_line(repo, default)
    folded = {fold(p) for p in paths}
    for sha, *parents in chain:
        if len(parents) == 1:
            if _touched(repo, sha) & folded:
                return False
            if clean_commit is None or not clean_commit(parents[0], sha):
                return False
        elif len(parents) == 2:
            if not _plain_main_merge(repo, line, sha, parents[0], parents[1]):
                return False
        else:
            return False
    return _same_own_changes(repo, paths, shas, trees)


def bases(repo: Path, base: str, head: str, approved: str, default: Optional[str]) -> Optional[Tuple[str, str]]:
    if default:
        if not (_single_merge_base(repo, default, head) and _single_merge_base(repo, default, approved)):
            return None
        now_base = _git_out(repo, "merge-base", default, head)
        was_base = _git_out(repo, "merge-base", default, approved)
        if now_base != _git_out(repo, "rev-parse", f"{base}^{{commit}}"):
            return None
        return now_base, was_base
    return _git_out(repo, "merge-base", base, head), _git_out(repo, "merge-base", base, approved)


def carried(repo: Path, base: str, head: str, approved: str, paths: Optional[Set[str]],
            default: Optional[str] = None, approved_paths: Optional[Set[str]] = None,
            clean_commit: Optional[Callable[[str, str], bool]] = None) -> bool:
    if not paths or not COMMIT_SHA.match(approved):
        return False
    try:
        _git_out(repo, "cat-file", "-e", f"{approved}^{{commit}}")
        found = bases(repo, base, head, approved, default)
        if found is None:
            return False
        now_base, was_base = found
        trees = [_blobs(repo, sha) for sha in (now_base, head, was_base, approved)]
    except Exception:
        return False
    checked = set(paths) | set(approved_paths or ())
    now_base_tree, now_head_tree, was_base_tree, was_head_tree = trees
    if any(p not in now_base_tree and p not in now_head_tree for p in checked):
        return False
    if all((now_base_tree.get(p), now_head_tree.get(p)) == (was_base_tree.get(p), was_head_tree.get(p))
           for p in checked):
        return True
    if approved_paths is None:
        return False
    try:
        return _carried_over_main_merges(repo, base, head, approved, checked,
                                         (now_base, head, was_base, approved), tuple(trees), default, clean_commit)
    except Exception:
        return False


def _new_in_the_pr(repo: Path, changes: List[Change], base_shas: Tuple[str, str]) -> List[Change]:
    def absent(path: Optional[str]) -> bool:
        return path is not None and all(
            _run(repo, "cat-file", "-e", f"{sha}:{path}", check=False).returncode != 0 for sha in base_shas)

    out: List[Change] = []
    for c in changes:
        if c.status == "D" and absent(c.path):
            continue
        if c.status == "M" and absent(c.path):
            c = Change(c.path, "A", None, c.added, c.removed, c.binary)
        elif c.status == "R" and absent(c.path) and absent(c.old_path):
            c = Change(c.path, "A", None, c.added, c.removed, c.binary)
        out.append(c)
    return out


def _fit(text: str) -> str:
    return text if len(text) <= SUMMARY_MAX else text[:SUMMARY_MAX - 1] + "…"


def decide(reasons: List[str], reviews: List[Dict], head_sha: str,
           carries: Optional[Callable[[str], bool]] = None) -> Decision:
    if not reasons:
        return Decision(True, "Nothing protected", [])
    if approved_head(reviews, head_sha, MAINTAINERS):
        return Decision(True, _fit(f"Approved by the maintainer at {head_sha[:7]}"), list(reasons))
    if carries is not None:
        for sha in approval_commits(reviews, MAINTAINERS):
            if sha != head_sha and carries(sha):
                return Decision(True, _fit(f"Approved by the maintainer at {sha[:7]}, nothing protected since"),
                                list(reasons))
    more = f" (+{len(reasons) - 1} more)" if len(reasons) > 1 else ""
    first = reasons[0]
    room = SUMMARY_MAX - len("Needs the maintainer: ") - len(more)
    if len(first) > room:
        first = first[:room - 1] + "…"
    return Decision(False, f"Needs the maintainer: {first}{more}", list(reasons))


def decorate(decision: Decision, verdict: tier.Verdict) -> Decision:
    suffix = tier.summary_suffix(verdict)
    room = SUMMARY_MAX - len(suffix)
    summary = decision.summary
    if len(summary) > room:
        summary = summary[:room - 1] + "…"
    return Decision(decision.passed, summary + suffix, list(decision.details))


def _post(head_sha: str, state: str, context: str, description: str, target_url: Optional[str]) -> None:
    args = ["gh", "api", "--method", "POST", f"repos/{{owner}}/{{repo}}/statuses/{head_sha}",
            "-f", f"state={state}", "-f", f"context={context}", "-f", f"description={description}"]
    if target_url:
        args += ["-f", f"target_url={target_url}"]
    subprocess.run(args, check=True, stdout=subprocess.DEVNULL)


def post_status(head_sha: str, decision: Decision, target_url: Optional[str] = None) -> None:
    _post(head_sha, "success" if decision.passed else "failure", STATUS_CONTEXT, decision.summary, target_url)


def post_tier_status(head_sha: str, verdict: tier.Verdict, target_url: Optional[str] = None) -> None:
    _post(head_sha, "success", TIER_CONTEXT, tier.status_description(verdict), target_url)


def main(repo: Path, base: str, head: str, reviews_file: Optional[Path], post: bool,
         target_url: Optional[str] = None, rules_ref: Optional[str] = None,
         default_ref: Optional[str] = None) -> int:
    from guard.changes import diff
    from guard.zones import load

    zones = load(Path(repo) / "tools/guard/zones.json")
    reviews = json.loads(Path(reviews_file).read_text()) if reviews_file else []
    head_sha = subprocess.run(["git", "-C", str(repo), "rev-parse", head], check=True,
                              capture_output=True, text=True).stdout.strip()
    changes = diff(Path(repo), base, head)
    collisions = collision_reasons(Path(repo), base, head, changes)
    groups = checkin_groups(Path(repo), base, head)
    reasons = needs_maintainer(changes, zones) + collisions + [r for found, _ in groups for r in found]

    def carries(approved: str) -> bool:
        if collisions:
            return False
        try:
            found = bases(Path(repo), base, head_sha, approved, default_ref)
            if found is None:
                return False
            was_base = found[1]
            approved_paths = guarded_paths(diff(Path(repo), was_base, approved), zones,
                                           checkin_groups(Path(repo), was_base, approved))
        except Exception:
            return False
        if approved_paths is None:
            return False

        def clean_commit(parent: str, sha: str) -> bool:
            step = diff(Path(repo), parent, sha)
            return not (needs_maintainer(_new_in_the_pr(Path(repo), step, found), zones)
                        + collision_reasons(Path(repo), parent, sha, step)
                        + checkin_reasons(Path(repo), parent, sha))

        return carried(Path(repo), base, head_sha, approved, guarded_paths(changes, zones, groups),
                       default_ref, approved_paths, clean_commit)

    decision = decide(reasons, reviews, head_sha, carries)
    verdict: Optional[tier.Verdict] = None
    shown = decision
    try:
        verdict = tier.assess(Path(repo), base, head, tier.load_rules(Path(repo), rules_ref), changes)
        shadow_lines = [f"TIER {verdict.tier} (shadow)"] + [f"  {r}" for r in verdict.reasons]
        shown = decorate(decision, verdict)
    except Exception as e:
        verdict = None
        shown = decision
        shadow_lines = [f"TIER unknown (shadow error: {e.__class__.__name__})"]
    for line in decision.details:
        print(line)
    for line in shadow_lines:
        print(line)
    print(("PASS " if shown.passed else "FAIL ") + shown.summary)
    if post:
        post_status(head_sha, shown, target_url)
        if verdict is not None:
            try:
                post_tier_status(head_sha, verdict, target_url)
            except Exception as e:
                print(f"warning: the delivery-tier status was not posted ({e.__class__.__name__})")
        return 0
    return 0 if decision.passed else 1
