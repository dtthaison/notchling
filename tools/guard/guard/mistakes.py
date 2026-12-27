from __future__ import annotations

import re
from functools import lru_cache
from typing import Iterator, List, Optional, Set, Tuple

from guard.source import MARKS, kind, stripped

Found = List[Tuple[int, str]]

CALL_SPAN = 8
BINDING_REACH = 40
BINDING_DEPTH = 3
CONFIG_WRITE = re.compile(r"\b(?:fs::write|fs::rename|File::create)\s*\(")
PATH_TOKEN = re.compile(r"\"((?:[^\"\\]|\\.)*)\"|\b[a-z_][a-z0-9_]*\b")
CONFIG_PATH = re.compile(
    r"(?:\A|/)\.claude\.json\Z"
    r"|(?:\A|/)\.claude/+settings(?:\.local)?\.json\Z"
    r"|(?:\A|/)\.codex/+(?:config\.toml|auth\.json|models_cache\.json)\Z"
    r"|(?:\A|/)\.gemini/+(?:oauth_creds\.json|jetski-standalone-oauth-token)\Z")
BRACES = re.compile(r"[{}]")
FN_START = re.compile(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s")


SENTINEL = "\x01"


def _close_at(line: str, closer: str, raw: bool) -> int:
    if raw:
        at = line.find(closer)
        return at + len(closer) if at >= 0 else -1
    j = 0
    while j < len(line):
        if line[j] == "\\":
            j += 2
            continue
        if line[j] == "\"":
            return j + 1
        j += 1
    return -1


def _left_open(code: str) -> Tuple[str, bool]:
    stripped = code.rstrip()
    p = len(stripped) - 1
    h = 0
    while p - 1 - h >= 0 and stripped[p - 1 - h] == "#":
        h += 1
    raw = h > 0 or (p >= 1 and stripped[p - 1] == "r")
    return "\"" + "#" * h, raw


def code_lines(path: str, lines: List[str]) -> Tuple[List[str], List[str]]:
    code, kept = _code_lines(kind(path), tuple(lines))
    return list(code), list(kept)


@lru_cache(maxsize=1024)
def _code_lines(ext: str, lines: Tuple[str, ...]) -> Tuple[Tuple[str, ...], Tuple[str, ...]]:
    code: List[str] = []
    kept: List[str] = []
    open_string: Optional[Tuple[str, bool]] = None
    for line in lines:
        head = 0
        if open_string is not None:
            head = _close_at(line, *open_string)
            if head < 0:
                code.append(" " * len(line))
                kept.append(line)
                continue
            open_string = None
        elif not MARKS.search(line):
            code.append(line)
            kept.append(line)
            continue
        rest = line[head:]
        c, k = stripped(ext, rest + SENTINEL)
        if not c.endswith(SENTINEL) and k.endswith(SENTINEL):
            open_string = _left_open(c[:len(rest)])
        code.append(" " * head + c[:len(rest)])
        kept.append(line[:head] + k[:len(rest)])
    return tuple(code), tuple(kept)


def call_args(code: List[str], kept: List[str], i: int, col: int) -> Optional[List[str]]:
    c = "\n".join(code[i:i + CALL_SPAN])
    k = "\n".join(kept[i:i + CALL_SPAN])
    depth = 0
    parts: List[str] = []
    start = col + 1
    for j in range(col, len(c)):
        ch = c[j]
        if ch in "([{":
            depth += 1
        elif ch in ")]}":
            depth -= 1
            if depth == 0:
                parts.append(k[start:j])
                return [" ".join(p.split()) for p in parts if p.strip()]
        elif ch == "," and depth == 1:
            parts.append(k[start:j])
            start = j + 1
    return None


def _binding(code: List[str], kept: List[str], i: int, ident: str) -> Optional[Tuple[int, str]]:
    binding = re.compile(r"\blet\s+(?:mut\s+)?" + re.escape(ident) + r"\b\s*(?::[^=;]*)?=(?!=)")
    for j in range(i - 1, max(-1, i - BINDING_REACH - 1), -1):
        m = binding.search(code[j])
        if m:
            text = [kept[j][m.end():]]
            if ";" not in code[j][m.end():]:
                for n in range(j + 1, min(len(code), j + 4)):
                    text.append(kept[n])
                    if ";" in code[n]:
                        break
            return j, "\n".join(text)
        if FN_START.match(code[j]):
            return None
    return None


def _path_parts(code: List[str], kept: List[str], i: int, text: str, depth: int) -> List[str]:
    out: List[str] = []
    for m in PATH_TOKEN.finditer(text):
        if m.group(1) is not None:
            out.append(m.group(1))
            continue
        found = _binding(code, kept, i, m.group(0)) if depth > 0 else None
        if found is not None:
            out += _path_parts(code, kept, found[0], found[1], depth - 1)
    return out


def _names_config(code: List[str], kept: List[str], i: int, arg: str) -> bool:
    return CONFIG_PATH.search("/".join(_path_parts(code, kept, i, arg, BINDING_DEPTH))) is not None


def config_writes(path: str, lines: List[str], skip: Set[int]) -> Found:
    if not path.endswith(".rs") or not any("fs::" in l or "File::create" in l for l in lines):
        return []
    code, kept = code_lines(path, lines)
    out = []
    for i, c in enumerate(code):
        if i in skip:
            continue
        for m in CONFIG_WRITE.finditer(c):
            args = call_args(code, kept, i, m.end() - 1)
            if args is None:
                continue
            paths = args[:2] if m.group(0).startswith("fs::rename") else args[:1]
            if any(_names_config(code, kept, i, arg) for arg in paths):
                out.append((i + 1, lines[i].strip()))
                break
    return out


ASSERT_CALL = re.compile(r"(?<![\w:])(assert(?:_eq|_ne)?)!\s*\(")
SIMPLE = re.compile(r"\A(?:&\s*)?(?:[A-Za-z_][\w]*(?:(?:\.|::)[A-Za-z_]\w*)*|-?\d[\w.]*|\"[^\"\\{}]*\"|'[^'\\]')\Z")
LITERAL_VALUE = re.compile(r"\A(?:-?\d[\w.]*|\"[^\"\\{}]*\"|'[^'\\]'|true|false)\Z")
OR_NOT = re.compile(r"\A(!\s*)?(.+?)\s*\|\|\s*(!\s*)?(.+)\Z")
TEST_ATTR = re.compile(r"^\s*#\[(?:tokio::)?test\b")
TEST_FN = re.compile(r"^\s*(?:pub\s+)?(?:async\s+)?fn\s+\w+")
LET_LITERAL = re.compile(r"^\s*let\s+(mut\s+)?([a-z_]\w*)\s*(?::[^=;]*)?=\s*(.+?)\s*;\s*$")
CALLS = re.compile(r"[(\[?!]|\.await\b")


def _assert_always_holds(name: str, args: List[str]) -> bool:
    if name in ("assert_eq", "assert_ne"):
        return len(args) >= 2 and args[0] == args[1] and SIMPLE.match(args[0]) is not None
    if not args:
        return False
    first = args[0]
    if first in ("true", "!false"):
        return True
    m = OR_NOT.match(first)
    return (m is not None and bool(m.group(1)) != bool(m.group(3)) and m.group(2) == m.group(4)
            and SIMPLE.match(m.group(2)) is not None)


def _test_fns(code: List[str]) -> Iterator[Tuple[int, int, int]]:
    i = 0
    while i < len(code):
        if not TEST_ATTR.match(code[i]):
            i += 1
            continue
        j = i + 1
        while j < len(code) and j < i + 6 and not TEST_FN.match(code[j]):
            j += 1
        if j >= len(code) or not TEST_FN.match(code[j]):
            i += 1
            continue
        depth, opened = 0, None
        for k in range(j, len(code)):
            for brace in BRACES.finditer(code[k]):
                ch = brace.group()
                if ch == "{":
                    depth += 1
                    if opened is None:
                        opened = (k, brace.start())
                elif ch == "}" and opened is not None:
                    depth -= 1
                    if depth == 0:
                        yield j, opened[0], k
                        break
            else:
                continue
            break
        i = j + 1


def _body(code: List[str], start: int, end: int) -> str:
    text = "\n".join(code[start:end + 1])
    return text[text.find("{") + 1:text.rfind("}")]


def _last_literal_binding(code: List[str], kept: List[str], start: int, i: int, ident: str) -> Optional[str]:
    word = re.compile(r"\b" + re.escape(ident) + r"\b")
    for j in range(i - 1, start - 1, -1):
        m = LET_LITERAL.match(kept[j])
        if m and m.group(2) == ident and not m.group(1):
            value = " ".join(m.group(3).split())
            return value if LITERAL_VALUE.match(value) else None
        if word.search(code[j]):
            return None
    return None


def _asserts_its_own_constant(name: str, args: List[str], code: List[str], kept: List[str],
                              start: int, i: int) -> bool:
    if name != "assert_eq" or len(args) < 2:
        return False
    for ident, value in ((args[0], args[1]), (args[1], args[0])):
        if re.fullmatch(r"[a-z_]\w*", ident) and LITERAL_VALUE.match(value):
            if _last_literal_binding(code, kept, start, i, ident) == value:
                return True
    return False


def tautologies(path: str, lines: List[str]) -> Found:
    if not path.endswith(".rs") or not any("assert" in l or "test" in l for l in lines):
        return []
    code, kept = code_lines(path, lines)
    hits = {}
    for i, c in enumerate(code):
        if "assert" not in c:
            continue
        for m in ASSERT_CALL.finditer(c):
            args = call_args(code, kept, i, m.end() - 1)
            if args is not None and _assert_always_holds(m.group(1), args):
                hits[i] = lines[i].strip()
    for fn, start, end in _test_fns(code):
        if not CALLS.search(_body(code, start, end)):
            hits[fn] = lines[fn].strip()
            continue
        for i in range(start, end + 1):
            for m in ASSERT_CALL.finditer(code[i]):
                args = call_args(code, kept, i, m.end() - 1)
                if args is not None and _asserts_its_own_constant(m.group(1), args, code, kept, start, i):
                    hits[i] = lines[i].strip()
    return [(i + 1, text) for i, text in sorted(hits.items())]
