from __future__ import annotations

import re
from collections import Counter
from typing import List, Optional

from guard.changes import Change

RULE = "GUARD-SCHEMA-BUMP"
STORE = "crates/engine/src/store.rs"
CREATE = re.compile(
    r"\bCREATE\s+(?:(?:TEMP|TEMPORARY)\s+)?(?:UNIQUE\s+)?(?:VIRTUAL\s+)?(?:TABLE|INDEX|VIEW|TRIGGER)\b",
    re.IGNORECASE,
)
SCHEMA = re.compile(r"^\s*const SCHEMA: i64 = (\d+);")


def _create(text: str) -> Optional[str]:
    return " ".join(text.split()) if CREATE.search(text) else None


def _schema(text: str) -> Optional[int]:
    m = SCHEMA.match(text)
    return int(m.group(1)) if m else None


def scan(changes: List[Change]) -> List[str]:
    reasons: List[str] = []
    for c in changes:
        if c.path != STORE or c.status not in ("M", "A", "R"):
            continue
        added = Counter(t for t in (_create(text) for _, text in c.added) if t)
        removed = Counter(t for t in (_create(text) for text in c.removed) if t)
        changed = sorted(((added - removed) + (removed - added)).elements())
        if not changed:
            continue
        new = [n for n in (_schema(text) for _, text in c.added) if n is not None]
        old = [n for n in (_schema(text) for text in c.removed) if n is not None]
        if new and old and max(new) > max(old):
            continue
        reasons.append(f"{RULE}: {c.path} changes {changed[0]} without raising SCHEMA")
    return reasons
