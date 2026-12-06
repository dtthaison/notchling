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
    "notchling": ["Notchling Agent", "Notchling's agent", "Notchling's own agent"],
}
FRAGMENT = re.compile(r"^changes/[^/]+\.md$")
FRONT = re.compile(r"\A---\r?\n(.*?)\r?\n---\r?\n?", re.DOTALL)
KIND = re.compile(r"^kind:\s*(\S+)", re.MULTILINE)
WORD = re.compile(r"preview", re.IGNORECASE)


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


def kind_of(text: str) -> Optional[str]:
    match = FRONT.match(text)
    if match is None:
        return None
    kind = KIND.search(match.group(1))
    return kind.group(1).strip("\"'").lower() if kind is not None else None


def body_of(text: str) -> str:
    match = FRONT.match(text)
    return text if match is None else text[match.end():]


def names(tool: str) -> "re.Pattern[str]":
    loose = "|".join(r"\s+".join(re.escape(w) for w in n.split()) for n in NAMES.get(tool, [tool]))
    return re.compile(r"(?<!\w)(?:%s)(?!\w)" % loose, re.IGNORECASE)


def offenders(text: str, tools: Set[str]) -> List[str]:
    if kind_of(text) in ("fix", "internal"):
        return []
    body = body_of(text)
    if WORD.search(body) is not None:
        return []
    return sorted(t for t in tools if names(t).search(body))


def fragments(repo: Path, base: str, head: str) -> List[str]:
    out = subprocess.run(["git", "-C", str(repo), "-c", "core.quotePath=false", "diff", "--name-only",
                          "--diff-filter=AMR", f"{base}...{head}"], check=True, capture_output=True)
    paths = out.stdout.decode("utf-8", errors="replace").splitlines()
    return [p for p in paths if FRAGMENT.match(p) and p != "changes/README.md"]


def scan(texts: Dict[str, str], tools: Set[str]) -> List[str]:
    reasons: List[str] = []
    for path, text in sorted(texts.items()):
        for tool in offenders(text, tools):
            reasons.append(f"{RULE}: {path} names {tool}, which is in preview, without the word preview; "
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
