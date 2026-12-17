from __future__ import annotations

import json
import re
from pathlib import Path
from typing import Dict, List, Optional, Set, Tuple, Union

from guard import agentpaths

RULE = "GUARD-APP-ONLY-REASON"
REASONS_FILE = Path("docs/app-only.toml")
REASONS = ("keep", "via", "plumbing")
TEXT_KEYS = ("reason", "why", "via")
FLAG_KEYS = ("settings",)
KEYS = TEXT_KEYS + FLAG_KEYS
COMMAND_PREFIX = "notchling "
HEADER = re.compile(r'^\[ops\."([^"\\]+)"\]\s*(?:#.*)?$')
PAIR = re.compile(r'^([A-Za-z_][A-Za-z0-9_-]*)\s*=\s*("(?:[^"\\]|\\.)*"|true|false)\s*(?:#.*)?$')

Value = Union[str, bool]
Entries = Dict[str, Dict[str, Value]]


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
                            f'key = "text" or key = true|false line inside one')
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
        if key in TEXT_KEYS and not isinstance(value, str):
            problems.append(f"{RULE}: {REASONS_FILE}:{n} has a {key} that is not a quoted string")
            continue
        if key in FLAG_KEYS and not isinstance(value, bool):
            problems.append(f"{RULE}: {REASONS_FILE}:{n} has a {key} that is not true or false")
            continue
        if key in entries[current]:
            problems.append(f"{RULE}: {REASONS_FILE}:{n} gives {current} a second {key}")
        entries[current][key] = value
    return entries, problems


def _name_problems(data: Dict) -> List[str]:
    problems = []
    for row in data["commands"]:
        name = row.get("command")
        if not isinstance(name, str):
            problems.append(f"{RULE}: {agentpaths.GOLDEN} has a command whose name {name!r} is not text")
        for used in row.get("ops", []):
            if not isinstance(used.get("op"), str):
                problems.append(f"{RULE}: {agentpaths.GOLDEN} command {name!r} has an op {used.get('op')!r} "
                                f"that is not text")
    for listed in agentpaths.LISTS:
        for entry in data[listed]:
            if not isinstance(entry.get("op"), str):
                problems.append(f"{RULE}: {agentpaths.GOLDEN} {listed} has an op {entry.get('op')!r} that is not text")
    return problems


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


def _known_ops(data: Dict) -> Set[str]:
    known = {used.get("op") for row in data["commands"] for used in row.get("ops", [])
             if isinstance(used.get("op"), str)}
    for listed in agentpaths.LISTS:
        known |= {e.get("op") for e in data[listed] if isinstance(e.get("op"), str)}
    return known


def is_settings(op: str, entry: Optional[Dict[str, Value]] = None) -> bool:
    return "settings" in op.split(".") or bool(entry and entry.get("settings") is True)


def _agent_paths(data: Dict) -> Tuple[Set[str], Set[str]]:
    ops: Set[str] = set()
    commands: Set[str] = set()
    for row in data["commands"]:
        agent = {used.get("op") for used in row.get("ops", [])
                 if used.get("tier") == "agent" and isinstance(used.get("op"), str)}
        ops |= agent
        if agent and isinstance(row.get("command"), str):
            commands.add(row["command"])
    return ops, commands


def _reaches(via: str, ops: Set[str], commands: Set[str]) -> bool:
    if via.startswith(COMMAND_PREFIX):
        return via[len(COMMAND_PREFIX):].strip() in commands
    return via in ops


def _entry_problems(op: str, entry: Dict[str, Value], ops: Set[str], commands: Set[str]) -> List[str]:
    problems = []
    reason = entry.get("reason")
    if reason not in REASONS:
        problems.append(f"{RULE}: {op} in {REASONS_FILE} has the reason {reason!r}, one of {', '.join(REASONS)}")
    why = entry.get("why")
    if not (isinstance(why, str) and why.strip()):
        problems.append(f"{RULE}: {op} in {REASONS_FILE} has no why")
    via = entry.get("via")
    if reason == "via":
        if not (isinstance(via, str) and via.strip()):
            problems.append(f"{RULE}: {op} in {REASONS_FILE} has the reason via and names no via")
        elif not _reaches(via, ops, commands):
            problems.append(f"{RULE}: {op} in {REASONS_FILE} has the via {via!r}, which is neither an agent-tier op "
                            f"of a command nor 'notchling <command>' of a command with an agent-tier op "
                            f"in {agentpaths.GOLDEN}")
    elif via is not None:
        problems.append(f"{RULE}: {op} in {REASONS_FILE} names a via but its reason is {reason!r}")
    if reason == "plumbing" and is_settings(op, entry):
        problems.append(f"{RULE}: {op} in {REASONS_FILE} is a Settings control and can't be plumbing: "
                        f"give agents a path (via) or say why it stays the user's (keep)")
    return problems


def check_reasons(golden_text: Optional[str], reasons_text: Optional[str]) -> List[str]:
    try:
        data = agentpaths.parse(golden_text)
    except ValueError as e:
        return [f"{RULE}: {agentpaths.GOLDEN} {e}"]
    names = _name_problems(data)
    if names:
        return names
    if reasons_text is None:
        return [f"{RULE}: {REASONS_FILE} is missing; give each op an agent sees as app_only a reason there"]
    entries, problems = parse_reasons(reasons_text)
    app_only = app_only_ops(data)
    known = _known_ops(data)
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
    reasons = repo / REASONS_FILE
    if not golden.is_file():
        if reasons.exists():
            return [f"{RULE}: {REASONS_FILE} is here but {agentpaths.GOLDEN} is missing, so no op can be checked"]
        return []
    reasons_text = reasons.read_text(encoding="utf-8") if reasons.is_file() else None
    return check_reasons(golden.read_text(encoding="utf-8"), reasons_text)
