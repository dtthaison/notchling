from __future__ import annotations

import os
import posixpath
import re
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Dict, List, Optional, Pattern, Tuple

from guard.mistakes import code_lines

Found = List[Tuple[int, str]]

UNIX_ONLY = re.compile(
    r"\bos\s*::\s*(?:unix\b|fd\b|\{[^}]*\b(?:unix|fd)\b)"
    r"|\bsignal\s*::\s*unix\b"
    r"|\bnix\s*::"
    r"|\btokio\s*::\s*net\s*::\s*Unix\w+"
    r"|\blibc\s*::\s*(?:kill|killpg|getuid|geteuid|getgid|getegid|getppid|getpgid|setsid|setpgid|fork|waitpid"
    r"|umask|fcntl|ioctl|mkfifo|sysconf|SIGKILL|SIGHUP|SIGUSR1|SIGUSR2|SIGCHLD|SIGPIPE|SIGQUIT|SIGCONT|SIGSTOP"
    r"|SIGWINCH)\b")
ABS_PATH = re.compile(
    r"\b(?:Path\s*::\s*new|PathBuf\s*::\s*from|Path\s*::\s*from|OsStr\s*::\s*new)\s*\(\s*&?\s*r?#*\"/"
    r"|\.join\(\s*&?\s*r?#*\"/[\w.~-]"
    r"|\"/tmp(?:/|\")")
FIELD = re.compile(r"(?:pub(?:\s*\([^)]*\))?\s+)?(?:r#)?\w+\s*:(?!:)")
MOD_DECL = re.compile(r"\bmod\s+(r#)?(\w+)\s*;")
PATH_ATTR = re.compile(r"\A\s*path\s*=\s*\"([^\"]+)\"\s*\Z")
CFG_ATTR = re.compile(r"\A\s*cfg\s*\((.*)\)\s*\Z", re.S)
CFG_TOKEN = re.compile(r"\s*(?:(\w+)|(\"[^\"]*\")|([(),=]))")
UNIX_OS = frozenset({"macos", "linux", "ios", "android", "freebsd", "netbsd", "openbsd", "dragonfly", "solaris",
                     "illumos", "tvos", "watchos", "visionos"})
ROOT_FILES = frozenset({"lib.rs", "main.rs", "build.rs"})
ROOT_DIRS = re.compile(r"\A(?:crates/[^/]+/)?(?:tests|examples|benches|src/bin)/[^/]+\.rs\Z")
SEARCH_DEPTH = 8


@dataclass
class Scan:
    file_gated: bool = False
    hits: List[Tuple[int, bool, int]] = field(default_factory=list)
    mods: List[Tuple[str, Optional[str], bool]] = field(default_factory=list)


def _cfg_tokens(text: str) -> Optional[List[str]]:
    out: List[str] = []
    i = 0
    while i < len(text):
        m = CFG_TOKEN.match(text, i)
        if m is None:
            return None if text[i:].strip() else out
        out.append(m.group(m.lastindex))
        i = m.end()
    return out


def _cfg_node(tokens: List[str], i: int) -> Tuple[Optional[tuple], int]:
    if i >= len(tokens) or not re.match(r"\w", tokens[i]):
        return None, i
    name = tokens[i]
    if i + 1 < len(tokens) and tokens[i + 1] == "=":
        value = tokens[i + 2].strip("\"") if i + 2 < len(tokens) else ""
        return ("kv", name, value), i + 3
    if i + 1 < len(tokens) and tokens[i + 1] == "(":
        children = []
        j = i + 2
        while j < len(tokens) and tokens[j] != ")":
            if tokens[j] == ",":
                j += 1
                continue
            child, j = _cfg_node(tokens, j)
            if child is None:
                return None, j
            children.append(child)
        return ("fn", name, children), j + 1
    return ("id", name), i + 1


def _is_windows(node: tuple) -> bool:
    if node[0] == "id":
        return node[1] == "windows"
    if node[0] == "kv":
        return node[1] in ("target_os", "target_family") and node[2] == "windows"
    return node[1] == "any" and bool(node[2]) and any(_is_windows(c) for c in node[2])


def implies_unix(node: Optional[tuple]) -> bool:
    if node is None:
        return False
    if node[0] == "id":
        return node[1] == "unix"
    if node[0] == "kv":
        return ((node[1] == "target_os" and node[2] in UNIX_OS)
                or (node[1] == "target_family" and node[2] == "unix")
                or (node[1] == "target_vendor" and node[2] == "apple"))
    name, children = node[1], node[2]
    if name == "all":
        return any(implies_unix(c) for c in children)
    if name == "any":
        return bool(children) and all(implies_unix(c) for c in children)
    if name == "not":
        return len(children) == 1 and _is_windows(children[0])
    return False


def cfg_implies(attr: str, holds: Callable[[Optional[tuple]], bool]) -> bool:
    m = CFG_ATTR.match(attr)
    if m is None:
        return False
    tokens = _cfg_tokens(m.group(1))
    if not tokens:
        return False
    node, end = _cfg_node(tokens, 0)
    return end == len(tokens) and holds(node)


def cfg_implies_unix(attr: str) -> bool:
    return cfg_implies(attr, implies_unix)


Gate = Callable[[str], bool]


def scan(path: str, lines: List[str], wanted: Pattern[str], gates: Gate = cfg_implies_unix) -> Scan:
    code, kept = code_lines(path, lines)
    out = Scan()
    depth = 0
    regions: List[List] = []
    pending = False
    pending_path: Optional[str] = None
    item_path: Optional[str] = None
    attr: Optional[List] = None
    for i, (c, k) in enumerate(zip(code, kept)):
        hits = {m.start() for m in wanted.finditer(k) if c[m.start():m.start() + 1] == k[m.start():m.start() + 1]}
        mods = {m.start(): m.group(2) for m in MOD_DECL.finditer(c)}
        j = 0
        while j < len(c):
            ch = c[j]
            if attr is not None:
                if ch == "[":
                    attr[1] += 1
                elif ch == "]":
                    attr[1] -= 1
                    if attr[1] == 0:
                        text = attr[2]
                        if gates(text):
                            if not attr[0]:
                                pending = True
                            elif depth == 0 and not regions:
                                out.file_gated = True
                            else:
                                regions.append([depth - 1, True, None])
                        pm = PATH_ATTR.match(text)
                        if pm and not attr[0]:
                            pending_path = pm.group(1)
                        attr = None
                        j += 1
                        continue
                attr[2] += k[j]
                j += 1
                continue
            if ch == "#" and (c.startswith("[", j + 1) or c.startswith("![", j + 1)):
                inner = c[j + 1] == "!"
                attr = [inner, 1, ""]
                j += 3 if inner else 2
                continue
            if ch.isspace():
                j += 1
                continue
            if pending_path is not None:
                item_path, pending_path = pending_path, None
            if pending:
                regions.append([depth, False, 0 if FIELD.match(c, j) else None])
                pending = False
            gated = out.file_gated or bool(regions)
            if j in hits:
                out.hits.append((i, gated, j))
            if j in mods:
                out.mods.append((mods[j], item_path, gated))
            if ch in "([{":
                if ch == "{" and regions and regions[-1][0] == depth:
                    regions[-1][1] = True
                if ch == "{":
                    item_path = None
                depth += 1
            elif ch in ")]}":
                depth -= 1
                while regions and (regions[-1][0] > depth or (regions[-1][0] == depth and regions[-1][1] and ch == "}")):
                    regions.pop()
            elif ch in "<>" and regions and regions[-1][2] is not None and c[j - 1:j] not in ("-", "="):
                regions[-1][2] += 1 if ch == "<" else -1
            elif ch == "," and regions and regions[-1][0] == depth and regions[-1][2] is not None and regions[-1][2] <= 0:
                regions.pop()
            elif ch == ";":
                item_path = None
                while regions and regions[-1][0] == depth and not regions[-1][1]:
                    regions.pop()
            j += 1
    return out


_SCANS: Dict[Tuple[str, str, Gate], Scan] = {}
_GATED: Dict[Tuple[str, str, Gate], bool] = {}


def _read(repo: Path, path: str) -> Optional[List[str]]:
    try:
        return (Path(repo) / path).read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeDecodeError):
        return None


def _decls(repo: Path, path: str, gates: Gate) -> Optional[Scan]:
    key = (str(repo), path, gates)
    if key not in _SCANS:
        lines = _read(repo, path)
        if lines is None:
            return None
        _SCANS[key] = scan(path, lines, MOD_DECL, gates)
    return _SCANS[key]


def _is_root(path: str) -> bool:
    return posixpath.basename(path) in ROOT_FILES or ROOT_DIRS.search(path) is not None


def _mod_base(declarer: str) -> str:
    folder = posixpath.dirname(declarer)
    if posixpath.basename(declarer) == "mod.rs" or _is_root(declarer):
        return folder
    return posixpath.join(folder, posixpath.basename(declarer)[:-3])


def _resolves(declarer: str, name: str, path_attr: Optional[str]) -> List[str]:
    if path_attr is not None:
        return [posixpath.normpath(posixpath.join(posixpath.dirname(declarer), path_attr))]
    base = _mod_base(declarer)
    return [posixpath.join(base, name + ".rs"), posixpath.join(base, name, "mod.rs")]


def _candidates(repo: Path, path: str) -> List[str]:
    folders = {posixpath.dirname(path), posixpath.dirname(posixpath.dirname(path))}
    out = []
    for folder in sorted(folders):
        try:
            names = sorted(os.listdir(Path(repo) / folder)) if folder else []
        except OSError:
            continue
        out += [posixpath.join(folder, n) for n in names if n.endswith(".rs") and posixpath.join(folder, n) != path]
    return out


_SOURCES: Dict[Tuple[str, str], List[Tuple[str, str]]] = {}


def _far_candidates(repo: Path, path: str) -> List[str]:
    parts = path.split("/")
    if len(parts) < 4 or parts[0] != "crates":
        return []
    crate = posixpath.join(*parts[:2])
    key = (str(repo), crate)
    if key not in _SOURCES:
        found = []
        for folder, _, names in os.walk(Path(repo) / crate / "src"):
            for n in names:
                if n.endswith(".rs"):
                    file = Path(folder) / n
                    lines = _read(repo, file.relative_to(repo).as_posix()) or []
                    text = "\n".join(l for l in lines if "path" in l)
                    if text:
                        found.append((file.relative_to(repo).as_posix(), text))
        _SOURCES[key] = sorted(found)
    named = "/" + parts[-1] + "\""
    near = set(_candidates(repo, path))
    return [p for p, text in _SOURCES[key] if named in text and p != path and p not in near]


def _declarations(repo: Path, path: str, candidates: List[str], depth: int, gates: Gate) -> List[bool]:
    found = []
    for cand in candidates:
        decls = _decls(repo, cand, gates)
        if decls is None:
            continue
        for name, path_attr, gated in decls.mods:
            if path in _resolves(cand, name, path_attr):
                found.append(gated or file_gated(repo, cand, decls, depth + 1, gates))
    return found


def file_gated(repo: Path, path: str, own: Optional[Scan] = None, depth: int = 0,
               gates: Gate = cfg_implies_unix) -> bool:
    key = (str(repo), path, gates)
    if key in _GATED:
        return _GATED[key]
    own = own if own is not None else _decls(repo, path, gates)
    result = bool(own and own.file_gated)
    if not result and not _is_root(path) and depth < SEARCH_DEPTH:
        found = (_declarations(repo, path, _candidates(repo, path), depth, gates)
                 or _declarations(repo, path, _far_candidates(repo, path), depth, gates))
        result = bool(found) and all(found)
    _GATED[key] = result
    return result


def ungated(path: str, lines: List[str], repo: Path, wanted: Pattern[str], gates: Gate = cfg_implies_unix) -> Found:
    s = scan(path, lines, wanted, gates)
    if s.file_gated:
        return []
    open_hits = [(i, j) for i, gated, j in s.hits if not gated]
    if not open_hits or file_gated(repo, path, s, gates=gates):
        return []
    return [(i + 1, lines[i].strip()) for i in dict.fromkeys(i for i, _ in open_hits)]


def unix_only(path: str, lines: List[str], repo: Path) -> Found:
    if not path.endswith(".rs") or not any(UNIX_ONLY.search(l) for l in lines):
        return []
    return ungated(path, lines, repo, UNIX_ONLY)


def test_abs_path(path: str, lines: List[str], repo: Path) -> Found:
    if not path.endswith(".rs") or not any(ABS_PATH.search(l) for l in lines):
        return []
    return ungated(path, lines, repo, ABS_PATH)
