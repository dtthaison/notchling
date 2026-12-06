from __future__ import annotations

import json
import re
import subprocess
from pathlib import Path
from typing import Dict, List, Optional, Set

RULE = "GUARD-PREVIEW"
GAPS = Path("crates/engine/src/contract/gaps.json")
GATE = frozenset({"session.new", "turn.send", "session.remove", "account.manage"})
NAMES: Dict[str, List[str]] = {
    "claude": ["Claude Code"],
    "codex": ["Codex"],
    "antigravity": ["Antigravity", "agy"],
    "notchling": ["Notchling Agent"],
}
FRAGMENT = re.compile(r"^changes/[^/]+\.md$")
PROVIDER = re.compile(r"\bproviders?\b", re.IGNORECASE)
PREVIEW = re.compile(r"\bpreview\b", re.IGNORECASE)


def _show(repo: Path, sha: str, path: str) -> Optional[str]:
    r = subprocess.run(["git", "-C", str(repo), "show", f"{sha}:{path}"], capture_output=True)
    return r.stdout.decode("utf-8", errors="replace") if r.returncode == 0 else None


def preview_tools(gaps_text: Optional[str]) -> Set[str]:
    if gaps_text is None:
        return set()
    entries = json.loads(gaps_text)["entries"]
    tools: Set[str] = set()
    for entry in entries:
        tool, _, capability = entry.partition(" ")
        if capability in GATE:
            tools.add(tool)
    return tools


def named(text: str, tool: str) -> bool:
    return any(re.search(r"\b%s\b" % re.escape(name), text, re.IGNORECASE) for name in NAMES.get(tool, [tool]))


def offenders(text: str, tools: Set[str]) -> List[str]:
    if not PROVIDER.search(text) or PREVIEW.search(text):
        return []
    return sorted(t for t in tools if named(text, t))


def fragments(repo: Path, base: str, head: str) -> List[str]:
    out = subprocess.run(["git", "-C", str(repo), "-c", "core.quotePath=false", "diff", "--name-only",
                          "--diff-filter=AMR", f"{base}...{head}"], check=True, capture_output=True)
    paths = out.stdout.decode("utf-8", errors="replace").splitlines()
    return [p for p in paths if FRAGMENT.match(p) and p != "changes/README.md"]


def scan(texts: Dict[str, str], tools: Set[str]) -> List[str]:
    reasons: List[str] = []
    for path, text in sorted(texts.items()):
        for tool in offenders(text, tools):
            reasons.append(f"{RULE}: {path} calls {tool} a provider while it is in preview; "
                           f"say it is a preview, or close its gaps in {GAPS}")
    return reasons


def reasons(repo: Path, base: str, head: str) -> List[str]:
    try:
        tools = preview_tools(_show(repo, head, GAPS.as_posix()))
    except (ValueError, KeyError, TypeError, AttributeError):
        return [f"{RULE}: {GAPS} at the head is unreadable"]
    if not tools:
        return []
    texts: Dict[str, str] = {}
    for path in fragments(repo, base, head):
        text = _show(repo, head, path)
        if text is not None:
            texts[path] = text
    return scan(texts, tools)
