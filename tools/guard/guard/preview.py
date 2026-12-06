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
BARE = {"notchling": "Notchling"}
FRAGMENT = re.compile(r"^changes/[^/]+\.md$")
FRONT = re.compile(r"\A---\r?\n(.*?)\r?\n---\r?\n?", re.DOTALL)
KIND = re.compile(r"^kind:\s*(\S+)", re.MULTILINE)
CODE = re.compile(r"`[^`\n]*`")
COMMAND = re.compile(r"\bnotchling\s+providers\b", re.IGNORECASE)
CLAUSES = re.compile(r"(?<=[.!?])\s+|[;\n]+")
COPULA = r"(?:is|are|now|becomes?|became|remains?|as|joins?)"
ROLE = (r"\bproviders?\b(?=\s*(?:$|[.,;:()!?]|\s(?:like|such|with|alongside|and|or|in|for|that|which|on|of|as|next|too|now)\b))"
        r"|\b(?:first-class|full-fledged|fully supported)\b")
PREVIEW = re.compile(r"\b(?:in|still|only|as)\s+(?:a\s+)?preview\b|\ba\s+preview\b", re.IGNORECASE)
NEGATED = re.compile(r"\b(?:no longer|not|never|out of|isn't|is no|no more|beyond|past|left)\b[^.]{0,24}\bpreview\b", re.IGNORECASE)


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


def body_of(text: str) -> Optional[str]:
    match = FRONT.match(text)
    if match is None:
        return text
    kind = KIND.search(match.group(1))
    if kind is not None and kind.group(1).strip("\"'").lower() == "internal":
        return None
    return text[match.end():]


def clauses(text: str) -> List[str]:
    plain = COMMAND.sub(" ", CODE.sub(" ", text))
    return [c.strip() for c in CLAUSES.split(plain) if c.strip()]


def subject(tool: str) -> "re.Pattern[str]":
    loose = "|".join(re.escape(n) for n in NAMES.get(tool, [tool]))
    parts = [r"(?:%s)(?:\W+\w+){0,4}?\W+%s\b" % (loose, COPULA)]
    if tool in BARE:
        parts.append(r"%s\s+(?:is|are|becomes?)\b" % re.escape(BARE[tool]))
    return re.compile("(?:%s)[^.;]*?(?:%s)" % ("|".join(parts), ROLE), re.IGNORECASE)


def previewed(clause: str) -> bool:
    return PREVIEW.search(clause) is not None and NEGATED.search(clause) is None


def offenders(text: str, tools: Set[str]) -> List[str]:
    body = body_of(text)
    if body is None:
        return []
    found: Set[str] = set()
    for clause in clauses(body):
        for tool in tools:
            if subject(tool).search(clause) and not previewed(clause):
                found.add(tool)
    return sorted(found)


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
