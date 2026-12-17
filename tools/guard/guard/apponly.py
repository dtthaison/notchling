from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Dict, List, Optional, Set, Tuple

from guard import agentpaths

RULE = "GUARD-APP-ONLY-REASON"
REASONS_FILE = Path("docs/app-only.toml")
REASONS = ("keep", "via", "plumbing")
KEYS = ("reason", "why", "via")
COMMAND_PREFIX = "notchling "
HEADER = re.compile(r'^\[ops\."([^"\\]+)"\]\s*(?:#.*)?$')
PAIR = re.compile(r'^([A-Za-z_][A-Za-z0-9_-]*)\s*=\s*("(?:[^"\\]|\\.)*")\s*(?:#.*)?$')

Entries = Dict[str, Dict[str, str]]


def parse_reasons(text: str) -> Tuple[Entries, List[str]]:
    entries: Entries = {}
    problems: List[str] = []
    current: Optional[str] = None
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        head = HEADER.match(line)
        if head:
            current = head.group(1)
            if current in entries:
                problems.append(f"{RULE}: {REASONS_FILE}:{n} lists {current} a second time")
            entries[current] = {}
            continue
        pair = PAIR.match(line)
        if not pair or current is None:
            problems.append(f'{RULE}: {REASONS_FILE}:{n} is neither an [ops."<op>"] table nor a '
                            f'key = "text" line inside one')
            continue
        key = pair.group(1)
        if key not in KEYS:
            problems.append(f"{RULE}: {REASONS_FILE}:{n} has the key {key}, one of {', '.join(KEYS)}")
            continue
        try:
            value = json.loads(pair.group(2))
        except ValueError:
            problems.append(f"{RULE}: {REASONS_FILE}:{n} has a {key} that is not a plain quoted string")
            continue
        if key in entries[current]:
            problems.append(f"{RULE}: {REASONS_FILE}:{n} gives {current} a second {key}")
        entries[current][key] = value
    return entries, problems


def app_only_ops(data: Dict) -> Dict[str, str]:
    found: Dict[str, str] = {}
    for entry in data["internal"]:
        op = entry.get("op")
        if isinstance(op, str) and entry.get("why") == "app_ui" and not entry.get("via"):
            found[op] = "internal, app_ui"
    for row in data["commands"]:
        for used in row.get("ops", []):
            op = used.get("op")
            if isinstance(op, str) and used.get("tier") == "app" and not used.get("via"):
                found[op] = f"command {row.get('command')}, tier app"
    return found


def is_settings(op: str) -> bool:
    return "settings" in op.split(".")


def _agent_paths(data: Dict) -> Tuple[Set[str], Set[str]]:
    ops = {used.get("op") for row in data["commands"] for used in row.get("ops", [])
           if used.get("tier") == "agent"}
    commands = {row.get("command") for row in data["commands"]}
    return ops, commands


def _reaches(via: str, ops: Set[str], commands: Set[str]) -> bool:
    if via.startswith(COMMAND_PREFIX):
        return via[len(COMMAND_PREFIX):].strip() in commands
    return via in ops


def _entry_problems(op: str, entry: Dict[str, str], ops: Set[str], commands: Set[str]) -> List[str]:
    problems = []
    reason = entry.get("reason")
    if reason not in REASONS:
        problems.append(f"{RULE}: {op} in {REASONS_FILE} has the reason {reason!r}, one of {', '.join(REASONS)}")
    if not (entry.get("why") or "").strip():
        problems.append(f"{RULE}: {op} in {REASONS_FILE} has no why")
    via = entry.get("via")
    if reason == "via":
        if not (via or "").strip():
            problems.append(f"{RULE}: {op} in {REASONS_FILE} has the reason via and names no via")
        elif not _reaches(via, ops, commands):
            problems.append(f"{RULE}: {op} in {REASONS_FILE} has the via {via!r}, which is neither an agent-tier op "
                            f"of a command nor 'notchling <command>' of {agentpaths.GOLDEN}")
    elif via is not None:
        problems.append(f"{RULE}: {op} in {REASONS_FILE} names a via but its reason is {reason!r}")
    if reason == "plumbing" and is_settings(op):
        problems.append(f"{RULE}: {op} in {REASONS_FILE} is a Settings control and can't be plumbing: "
                        f"give agents a path (via) or say why it stays the user's (keep)")
    return problems


def check_reasons(golden_text: Optional[str], reasons_text: Optional[str]) -> List[str]:
    try:
        data = agentpaths.parse(golden_text)
    except ValueError as e:
        return [f"{RULE}: {agentpaths.GOLDEN} {e}"]
    if reasons_text is None:
        return [f"{RULE}: {REASONS_FILE} is missing; give each op an agent sees as app_only a reason there"]
    entries, problems = parse_reasons(reasons_text)
    app_only = app_only_ops(data)
    known = agentpaths.placements(data)
    ops, commands = _agent_paths(data)
    for op in sorted(app_only):
        if op not in entries:
            problems.append(f"{RULE}: {op} ({app_only[op]}) is app_only to an agent and has no "
                            f'[ops."{op}"] table in {REASONS_FILE}')
    for op in sorted(entries):
        if op not in known:
            problems.append(f"{RULE}: {op} in {REASONS_FILE} is no op of {agentpaths.GOLDEN}; remove its table")
        elif op not in app_only:
            problems.append(f"{RULE}: {op} in {REASONS_FILE} is no longer app_only to an agent; remove its table")
        else:
            problems += _entry_problems(op, entries[op], ops, commands)
    return problems


def check(repo: Path) -> List[str]:
    repo = Path(repo)
    golden = repo / agentpaths.GOLDEN
    if not golden.is_file():
        return []
    reasons = repo / REASONS_FILE
    reasons_text = reasons.read_text(encoding="utf-8") if reasons.is_file() else None
    return check_reasons(golden.read_text(encoding="utf-8"), reasons_text)
