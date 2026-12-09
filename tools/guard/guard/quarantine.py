from __future__ import annotations

import json
import re
from datetime import date
from typing import Dict, List, Set

PATH = ".notchling/quarantine.json"
MAX_BYTES = 64 * 1024
MAX_ENTRIES = 200
EVIDENCE_MAX = 20
FIELD_MAX = 300
URL_MAX = 500
REQUIRED = ("test", "check", "issue", "added", "expires")
KNOWN = frozenset(REQUIRED) | {"os", "evidence"}
DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")


def _text_ok(value: object) -> bool:
    return isinstance(value, str) and 0 < len(value) < FIELD_MAX and not any(ord(c) < 32 or ord(c) == 127 for c in value)


def _date_ok(value: object) -> bool:
    if not isinstance(value, str) or not DATE.match(value):
        return False
    try:
        date.fromisoformat(value)
    except ValueError:
        return False
    return True


def _url_ok(value: object) -> bool:
    return (
        isinstance(value, str)
        and value.startswith("https://")
        and len(value) > len("https://")
        and len(value) <= URL_MAX
        and not any(c.isspace() or ord(c) < 32 or ord(c) == 127 for c in value)
    )


def _entry_problems(index: int, entry: object) -> List[str]:
    where = f"entry {index + 1}"
    if not isinstance(entry, dict):
        return [f"{where} is not an object"]
    problems = [f"{where} has an unknown key {key!r}" for key in entry if key not in KNOWN]
    problems += [f"{where} has no {key}" for key in REQUIRED if key not in entry]
    for key in ("test", "check"):
        if key in entry and not _text_ok(entry[key]):
            problems.append(f"{where}: {key} is plain text of under {FIELD_MAX} characters")
    if "os" in entry and not _text_ok(entry["os"]):
        problems.append(f"{where}: os is plain text of under {FIELD_MAX} characters")
    issue = entry.get("issue", 1)
    if "issue" in entry and (isinstance(issue, bool) or not isinstance(issue, int) or issue <= 0):
        problems.append(f"{where}: issue is an issue number")
    for key in ("added", "expires"):
        if key in entry and not _date_ok(entry[key]):
            problems.append(f"{where}: {key} is a date like 2026-12-31")
    evidence = entry.get("evidence", [])
    if not isinstance(evidence, list) or len(evidence) > EVIDENCE_MAX or not all(_url_ok(u) for u in evidence):
        problems.append(f"{where}: evidence is at most {EVIDENCE_MAX} https links")
    return problems


def problems(text: str) -> List[str]:
    if len(text.encode("utf-8")) > MAX_BYTES:
        return [f"the file is over {MAX_BYTES // 1024} KiB"]
    if not text.strip():
        return []
    try:
        data = json.loads(text)
    except ValueError as error:
        return [f"it is not JSON: {error}"]
    if not isinstance(data, list):
        return ["it is a list of tests"]
    if len(data) > MAX_ENTRIES:
        return [f"it lists over {MAX_ENTRIES} tests"]
    out: List[str] = []
    for index, entry in enumerate(data):
        out += _entry_problems(index, entry)
    return out


def entries(text: str) -> List[Dict[str, object]]:
    found = problems(text)
    if found:
        raise ValueError(found[0])
    return json.loads(text) if text.strip() else []


def live(text: str, check: str, os_name: str, today: str) -> List[str]:
    names: Set[str] = set()
    for entry in entries(text):
        if entry["check"] != check or str(entry["expires"]) <= today:
            continue
        if entry.get("os") not in (None, os_name):
            continue
        names.add(str(entry["test"]))
    return sorted(names)
