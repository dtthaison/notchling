from __future__ import annotations

import re
from pathlib import Path
from typing import List, Optional

from guard import platform_lint

PANIC = re.compile(r"\.\s*unwrap(?:_err)?\s*\(\s*\)"
                   r"|\.\s*expect(?:_err)?\s*(?:\(|\Z)"
                   r"|(?<!\w)(?:Option|Result)\s*(?:::\s*<[^()]*>\s*)?::\s*(?:unwrap|expect)(?:_err)?\b"
                   r"|(?<!\w)(?:panic|unreachable|todo|unimplemented)\s*!(?!=)")
TEST_ATTR = re.compile(r"\A\s*(?:tokio\s*::\s*)?test\s*(?:\(|\Z)")
TEST_FEATURES = frozenset({"testkit"})


def _implies_test(node: Optional[tuple]) -> bool:
    if node is None:
        return False
    if node[0] == "id":
        return node[1] == "test"
    if node[0] == "kv":
        return node[1] == "feature" and node[2] in TEST_FEATURES
    name, children = node[1], node[2]
    if name == "all":
        return any(_implies_test(c) for c in children)
    if name == "any":
        return bool(children) and all(_implies_test(c) for c in children)
    return False


def test_only(attr: str) -> bool:
    return TEST_ATTR.match(attr) is not None or platform_lint.cfg_implies(attr, _implies_test)


def no_panic(path: str, lines: List[str], repo: Path) -> platform_lint.Found:
    if not any(PANIC.search(l) for l in lines):
        return []
    return platform_lint.ungated(path, lines, repo, PANIC, test_only)
