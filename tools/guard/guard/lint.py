from __future__ import annotations

import json
import posixpath
import re
import subprocess
import sys
from collections import Counter
from dataclasses import dataclass
from pathlib import Path
from typing import Callable, List, Optional, Tuple

from guard import apponly, locale_lint, mistakes, panic_lint, platform_lint, protocol_additive, quarantine
from guard.source import strip_code, strip_comments
from guard.tomldeps import lines_naming_outside_macos
from guard.zones import glob_regex

EXCLUDE = ("tools/**", "apps/flutter/test/**", "crates/engine/tests/fixtures/notchling/**", "crates/engine/tests/fixtures/console/**")
BASELINE = Path("tools/guard/lint-baseline.json")

Found = List[Tuple[int, str]]
Check = Callable[[str, List[str], Path], Found]


@dataclass(frozen=True)
class Rule:
    id: str
    why: str
    paths: Tuple[str, ...]
    check: Check
    bad: Tuple[str, str]
    good: Tuple[str, str]
    exclude: Tuple[str, ...] = EXCLUDE
    warn: bool = False
    probe_files: Tuple[Tuple[str, str], ...] = ()

    def applies(self, path: str) -> bool:
        if any(glob_regex(g).match(path) for g in self.exclude):
            return False
        return any(glob_regex(g).match(path) for g in self.paths)


@dataclass(frozen=True)
class Violation:
    rule: str
    path: str
    line: int
    text: str
    warn: bool = False


def _code_words(*words: str) -> Check:
    regs = [(w, re.compile(rf"\b{re.escape(w)}\b")) for w in words]

    def check(path: str, lines: List[str], repo: Path) -> Found:
        return [(i + 1, l.strip()) for i, l in enumerate(lines)
                if any(w in l and r.search(strip_code(path, l)) for w, r in regs)]
    return check


def _gpui_macos_only(path: str, lines: List[str], repo: Path) -> Found:
    return lines_naming_outside_macos(lines, "gpui")


GENERATED_FILES = frozenset({
    "crates/protocol/src/generated.rs",
    "apps/flutter/lib/core/protocol/generated.dart",
})
GENERATED_DIRS = ("apps/flutter/lib/l10n/", "crates/locale/src/generated/")


def _file_size(limit: int) -> Check:
    def check(path: str, lines: List[str], repo: Path) -> Found:
        if path in GENERATED_FILES or path.startswith(GENERATED_DIRS):
            return []
        return [(0, f"over {limit} lines")] if len(lines) > limit else []
    return check


KINDS_DIR = "crates/events/src/kinds/"
KINDS_TEXT = [re.compile(p) for p in (r"\bString\b", r"\bstr\b", r"\bValue\b", r"Vec<u8>")]
LOG_FIELD_IMPL = re.compile(r"^\s*impl\b.*\bLogField\b\s+for\b")
FIELD_FILE = re.compile(r"crates/events/src/field[^/]*\.rs\Z")


def _log_no_text(path: str, lines: List[str], repo: Path) -> Found:
    if not path.endswith(".rs"):
        return []
    in_kinds = path.startswith(KINDS_DIR)
    field_file = FIELD_FILE.match(path) is not None
    out = []
    for i, l in enumerate(lines):
        if not in_kinds and "LogField" not in l:
            continue
        code = strip_code(path, l)
        if in_kinds and any(r.search(code) for r in KINDS_TEXT):
            out.append((i + 1, l.strip()))
        elif not field_file and LOG_FIELD_IMPL.search(code):
            out.append((i + 1, l.strip()))
    return out


LOG_OUTPUT_FILES = tuple(f"crates/notchlingd/src/{n}.rs" for n in (
    "clients", "pages/cli", "models_cli", "shells/cli", "switch/cli", "session/cli", "cluster/admin_cli", "accounts/cli", "agent/endpoint_cli", "agent/mcp_cli", "claude_mcp_cli", "service", "lib", "main")) + tuple(f"crates/notchlingd-core/src/{n}.rs" for n in (
    "vault/cli", "delegate/cli", "settings/cli", "consent/cli", "jobs_cli", "machines_cli")) + (
    "crates/app/src/mac/render.rs", "crates/app/src/mac/bench.rs", "crates/app/src/chat/view/list_probe_run.rs", "crates/embed/src/main.rs")
LOG_WRITER_EXCLUDE = EXCLUDE + ("crates/events/**", "**/*_tests.rs", "**/tests_*.rs", "**/tests.rs",
                                "**/testutil.rs", "**/test_support.rs") + LOG_OUTPUT_FILES
LOG_PRINT = [re.compile(p) for p in (r"(?<![\w:])e?print(ln)?!", r"(?<![\w:])(?:tracing|log)::\w+!",
                                     r"^\s*use\s+(?:tracing|log)::")]
TEST_MOD_OPEN = re.compile(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?mod\s+\w+\s*\{")


def _test_module_start(lines: List[str]) -> int:
    for i, l in enumerate(lines):
        if l.strip() != "#[cfg(test)]":
            continue
        for nxt in lines[i + 1:i + 4]:
            if not nxt.strip() or nxt.strip().startswith("#["):
                continue
            if TEST_MOD_OPEN.match(nxt):
                return i
            break
    return len(lines)


def _log_one_writer(path: str, lines: List[str], repo: Path) -> Found:
    out = []
    for i, l in enumerate(lines[:_test_module_start(lines)]):
        if not ("print" in l or "tracing" in l or "log" in l):
            continue
        code = strip_code(path, l)
        if any(r.search(code) for r in LOG_PRINT):
            out.append((i + 1, l.strip()))
    return out


UNBOUNDED_ALLOW = Path("tools/guard/unbounded-wait-allow.json")
WAIT_CALLS = [re.compile(p) for p in (r"\.recv\(\)(?!\s*\.await)", r"\.join\(\)", r"\.wait\([a-z_]\w*\)\s*(?:$|[;?]|\.(?:unwrap\w*|expect|map_err|ok)\b)", r"\.wait_while\(")]
SOCKET_OPEN = re.compile(r"\b(?:UnixStream|TcpStream)::(?:connect|pair)\b|\.accept\(\)")
READ_TIMEOUT = re.compile(r"\bset_read_timeout\b|\bset_nonblocking\b|\bpoll\b")


def unbounded_allow(repo: Path) -> List[dict]:
    path = Path(repo) / UNBOUNDED_ALLOW
    return json.loads(path.read_text())["entries"] if path.exists() else []


def _unbounded_wait(path: str, lines: List[str], repo: Path) -> Found:
    allowed = {(e["path"], " ".join(e["text"].split())) for e in unbounded_allow(repo) if e.get("reason")}
    body = lines[:_test_module_start(lines)]
    code = [strip_code(path, l) for l in body]
    bounded = any(READ_TIMEOUT.search(c) for c in code)
    out = []
    for i, c in enumerate(code):
        hit = any(r.search(c) for r in WAIT_CALLS) or (not bounded and SOCKET_OPEN.search(c))
        if hit and (path, " ".join(body[i].split())) not in allowed:
            out.append((i + 1, body[i].strip()))
    return out


CLAUDE_FILE_STRICT = re.compile(r"\bserde_json\s*::\s*(?:de\s*::\s*)?from_(?:slice|str|reader)\b")
CLAUDE_FILE_BARE = re.compile(r"(?<![\w:.])from_(?:slice|str|reader)\b")
CLAUDE_FILE_DE = re.compile(r"(?<![\w:.])de\s*::\s*from_(?:slice|str|reader)\b")
CLAUDE_FILE_FN = re.compile(r"\bfn\s+from_(?:slice|str|reader)\b")
CLAUDE_FILE_NAMED = re.compile(r"state\.json|\"respawnFlags\"|\"inFlight\"")
SESSIONS_DIR = re.compile(r"\.join\(\s*\"sessions\"\s*\)")
USE_STATEMENT = re.compile(r"(?<![\w])use\s+([^;]*);")
SERDE_JSON_USE = re.compile(r"\s*serde_json\s*::")
SERDE_JSON_GLOB = re.compile(r"\s*serde_json\s*::\s*\*\s*\Z")
CLAUDE_FILE_ALLOW = Path("tools/guard/claude-file-parse-allow.json")


def claude_file_allow(repo: Path) -> List[dict]:
    path = Path(repo) / CLAUDE_FILE_ALLOW
    return json.loads(path.read_text())["entries"] if path.exists() else []


def _use_statements(code: List[str]) -> List[Tuple[int, int, str]]:
    text = "\n".join(code)
    out = []
    for m in USE_STATEMENT.finditer(text):
        first = text.count("\n", 0, m.start())
        out.append((first, first + m.group(0).count("\n"), m.group(1)))
    return out


def _claude_file_parse(path: str, lines: List[str], repo: Path) -> Found:
    body = lines[:_test_module_start(lines)]
    kept = [strip_comments(path, l) for l in body]
    names_session_file = any(CLAUDE_FILE_NAMED.search(k) for k in kept) or (
        any(SESSIONS_DIR.search(k) for k in kept) and any(".json" in k for k in kept))
    if not names_session_file:
        return []
    code = [strip_code(path, l) for l in body]
    uses = _use_statements(code)
    serde = [clause for _, _, clause in uses if SERDE_JSON_USE.match(clause)]
    bare = any(re.search(r"\bfrom_(?:slice|str|reader)\b", c) or SERDE_JSON_GLOB.match(c) for c in serde)
    de = any(re.search(r"\bde\b", c) or SERDE_JSON_GLOB.match(c) for c in serde)
    in_use = {i for first, last, _ in uses for i in range(first, last + 1)}
    allowed = {(e["path"], " ".join(e["text"].split())) for e in claude_file_allow(repo) if e.get("reason", "").strip()}
    out = []
    for i, c in enumerate(code):
        if i in in_use:
            continue
        hit = (CLAUDE_FILE_STRICT.search(c)
               or (bare and CLAUDE_FILE_BARE.search(c) and not CLAUDE_FILE_FN.search(c))
               or (de and CLAUDE_FILE_DE.search(c)))
        if hit and (path, " ".join(body[i].split())) not in allowed:
            out.append((i + 1, body[i].strip()))
    return out


TEST_FILES = EXCLUDE + ("**/*_tests.rs", "**/tests_*.rs", "**/tests.rs", "**/tests/**", "**/testutil.rs", "**/test_support.rs")
TEST_ONLY_FILES = ("**/*_tests.rs", "**/tests_*.rs", "**/tests.rs", "**/tests/**", "**/testutil.rs", "**/test_support.rs")
REAL_TOOL = re.compile(
    r"\bSystemSecurity\b"
    r"|\bCommand::new\(\s*(?:&?[\w:]*\b(?:SECURITY|KEYCHAIN_PROGRAM)\b|\"(?:[^\"]*/)?(?:security|ssh|gh)\")"
)
REAL_HOME = re.compile(
    r"\bhome_dir\(\)|\b(?:BaseDirs|UserDirs)::new\b|\benv::var(?:_os)?\(\s*\"(?:HOME|USERPROFILE)\"\s*\)"
)
AGENT_HOME = re.compile(r"\.(?:claude|codex|gemini)\b")
HOME_WINDOW = 6
CANDIDATE = re.compile(r"SystemSecurity|Command::new|home_dir|BaseDirs|UserDirs|HOME|USERPROFILE")


def _test_real_state(path: str, lines: List[str], repo: Path) -> Found:
    if not path.endswith(".rs") or not any(CANDIDATE.search(l) for l in lines):
        return []
    start = 0 if any(glob_regex(g).match(path) for g in TEST_ONLY_FILES) else _test_module_start(lines)
    out = []
    for i in range(start, len(lines)):
        if not CANDIDATE.search(lines[i]):
            continue
        code = strip_comments(path, lines[i])
        if REAL_TOOL.search(code):
            out.append((i + 1, lines[i].strip()))
        elif REAL_HOME.search(code):
            near = [strip_comments(path, l) for l in lines[max(start, i - HOME_WINDOW):i + HOME_WINDOW + 1]]
            if any(AGENT_HOME.search(c) for c in near):
                out.append((i + 1, lines[i].strip()))
    return out


TOOLS_DIR = Path(__file__).resolve().parents[2]
_STRIP: List = []


def _strip_comments_module():
    if not _STRIP:
        import importlib.util
        spec = importlib.util.spec_from_file_location("notchling_strip_comments", TOOLS_DIR / "strip_comments.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules[spec.name] = module
        spec.loader.exec_module(module)
        _STRIP.append(module)
    return _STRIP[0]


def _no_comments(path: str, lines: List[str], repo: Path) -> Found:
    sc = _strip_comments_module()
    lang = sc.language_of(path)
    if lang is None:
        return []
    file = Path(repo) / path
    text = sc.read_source(file) if file.is_file() else "\n".join(lines) + "\n"
    if text is None or (lang in ("rust", "dart") and "//" not in text and "/*" not in text):
        return []
    if sc.GENERATED_HEADER.search("\n".join(sc.split_lines(text, False)[:5])):
        return []
    return [(r.line, (r.text.strip().splitlines() or [r.kind])[0]) for r in sc.strip_text(lang, path, text, False).removed]


def _quarantine_parses(path: str, lines: List[str], repo: Path) -> Found:
    return [(0, problem) for problem in quarantine.problems("\n".join(lines) + "\n")]


NEUTRAL_TEST_FILES = TEST_ONLY_FILES + ("**/*_tests*.rs", "**/fake*.rs", "**/*_testkit.rs", "**/testkit.rs", "**/*_fake.rs",
                                        "**/benches/**", "**/examples/**")
PER_FILE_RULES = ("GUARD-TOOL-BRANCH", "GUARD-FORGE")
NO_FREE_SLOT_RULES = PER_FILE_RULES + ("LINT-NO-PANIC",)
GUARD_SOURCE = "tools/guard/guard/lint.py"
BASE_REF = "origin/main"
TOOL_KEYS = {"claude": "claude", "codex": "codex", "antigravity": "antigravity", "agy": "antigravity",
             "notchling": "notchling"}
TOOL_VARIANT = re.compile(r"\b[A-Z]\w*::(Claude|Codex|Antigravity|Agy|Notchling)\w*")
TOOL_STRING = re.compile(r"\"((?i:claude|codex|antigravity|agy))(?:[-:_ /.][^\"]*)?\"")
REF_BEFORE = re.compile(r"(?:[=!]=|(?<!\|)\|(?!\|)|\b(?:eq|eq_ignore_ascii_case|contains|starts_with|ends_with"
                        r"|strip_prefix|strip_suffix)\()\s*&?\s*(?:Some\(\s*)*\Z")
REF_AFTER = re.compile(r"\A\s*\)*\s*(?:[=!]=|\|(?!\|))")
CLOSURE_BEFORE = re.compile(r"(?:\A|[(,=]|\bmove)\s*\|[^|]*\|\s*&?\s*\Z")
LET_BEFORE = re.compile(r"\blet\b[^=;]*\Z")
MATCHES_OPEN = re.compile(r"\bmatches!\s*\(")
TOOL_HINT = re.compile(r"Claude|Codex|Antigravity|Agy|Notchling|\"(?i:claude|codex|antigravity|agy)")
TOOL_BRANCH_TEXT = "branch on a tool name"


def _test_mod_lines(path: str, lines: List[str]) -> set:
    skip: set = set()
    i = 0
    while i < len(lines):
        if lines[i].strip() == "#[cfg(test)]":
            j = i + 1
            while j < min(len(lines), i + 4) and (not lines[j].strip() or lines[j].strip().startswith("#[")):
                j += 1
            if j < len(lines) and TEST_MOD_OPEN.match(lines[j]):
                indent = lines[j][: len(lines[j]) - len(lines[j].lstrip())]
                k = j + 1
                while k < len(lines):
                    k += 1
                    if lines[k - 1].rstrip() == indent + "}":
                        break
                skip.update(range(i, k))
                i = k
                continue
        i += 1
    return skip


FOLDED_LIST = "modules.rs"


def _own_tools(path: str, repo: Optional[Path] = None) -> set:
    parts = path.split("/")
    owned = {TOOL_KEYS[p] for p in parts[:-1] if p in TOOL_KEYS}
    stem = parts[-1][:-3] if parts[-1].endswith(".rs") else parts[-1]
    if repo is not None and len(parts) > 1 and (Path(repo).joinpath(*parts[:-1]) / FOLDED_LIST).is_file():
        stem = f"{parts[-2]}_{stem}"
    key = stem.split("_")[0]
    if key in TOOL_KEYS and key != "notchling":
        owned.add(TOOL_KEYS[key])
    if path.startswith("crates/agent/"):
        owned.add("notchling")
    return owned


def _branch_refs(code: str, kept: str) -> List[str]:
    arrow = code.rfind("=>")
    opened = MATCHES_OPEN.search(code)
    refs = [(m.start(), m.end(), m.group(1)) for m in TOOL_VARIANT.finditer(code)]
    refs += [(m.start(), m.end(), m.group(1)) for m in TOOL_STRING.finditer(kept)]
    out = []
    for s, e, name in sorted(refs):
        before = code[:s]
        if CLOSURE_BEFORE.search(before) and not (s < arrow or REF_AFTER.match(code[e:])):
            continue
        if (s < arrow or (opened is not None and opened.end() <= s) or REF_BEFORE.search(before)
                or REF_AFTER.match(code[e:]) or LET_BEFORE.search(before)):
            out.append(TOOL_KEYS[name.lower()])
    return out


def _tool_branch(path: str, lines: List[str], repo: Path) -> Found:
    if not path.endswith(".rs"):
        return []
    own = _own_tools(path, repo)
    skip = _test_mod_lines(path, lines)
    out = []
    for i, l in enumerate(lines):
        if i in skip or not TOOL_HINT.search(l):
            continue
        out += [(i + 1, TOOL_BRANCH_TEXT) for tool in _branch_refs(strip_code(path, l), strip_comments(path, l))
                if tool not in own]
    return out


FORGE_CALL = re.compile(r"\"(?:[^\"\s]*/)?gh(?:\"|\s)|(?<![\w.-])(?:[\w-]+\.)*github(?:usercontent)?\.com\b"
                        r"|\bGH_(?:TOKEN|HOST|ENTERPRISE_TOKEN|REPO)\b|\b[Oo]cto(?:crab|cat)\b")
FORGE_TEXT = "direct GitHub call"
FORGE_ADAPTER = ("**/forge/github/**", "**/forge/github.rs")


def _forge_call(path: str, lines: List[str], repo: Path) -> Found:
    if not path.endswith(".rs"):
        return []
    skip = _test_mod_lines(path, lines)
    out = []
    for i, l in enumerate(lines):
        if i in skip or not ("gh" in l or "GH_" in l or "github" in l or "cto" in l):
            continue
        out += [(i + 1, FORGE_TEXT)] * len(FORGE_CALL.findall(strip_comments(path, l)))
    return out


COVERAGE_FILES = ("crates/engine/src/contract/*/support.rs", "crates/engine/src/contract/*/mod.rs")
COVERAGE_DENY = re.compile(r"^\s*#!\[\s*deny\s*\([^)]*\bclippy::wildcard_enum_match_arm\b")
COVERAGE_LOOSEN = re.compile(r"\b(?:allow|expect|warn)\s*\([^)]*\bclippy::(?:wildcard_enum_match_arm|restriction)\b")
PROVIDER_IMPL = re.compile(r"\bimpl\s+Provider\s+for\b")
NO_SUPPORT = "a provider folder with no support.rs"


def _coverage_kept(path: str, lines: List[str], repo: Path) -> Found:
    code = [strip_code(path, l) for l in lines]
    if path.endswith("/mod.rs"):
        if (Path(repo) / path).parent.joinpath("support.rs").is_file() or not any(PROVIDER_IMPL.search(c) for c in code):
            return []
        return [(0, NO_SUPPORT)]
    out = [(i + 1, "loosens clippy::wildcard_enum_match_arm") for i, c in enumerate(code) if COVERAGE_LOOSEN.search(c)]
    if not any(COVERAGE_DENY.search(c) for c in code):
        out.insert(0, (0, "no #![deny(clippy::wildcard_enum_match_arm)]"))
    return out


CONFIG_WRITER = "crates/platform/src/files.rs"


def _user_config_write(path: str, lines: List[str], repo: Path) -> Found:
    return mistakes.config_writes(path, lines, _test_mod_lines(path, lines))


def _tautological_test(path: str, lines: List[str], repo: Path) -> Found:
    return mistakes.tautologies(path, lines)


TEST_BINARY = "all"
TEST_BINARY_EXCEPTIONS: Tuple[str, ...] = (
    "crates/engine/tests/globals/main.rs",
    "crates/app/tests/globals/main.rs",
    "crates/locale/tests/before_start.rs",
    "crates/locale/tests/apply_once.rs",
    "crates/notchlingd/tests/open_files_churn.rs",
)


def _test_bin_root(parts: List[str]) -> Optional[str]:
    if len(parts) < 5:
        return None
    root = "/".join(parts[:4])
    if parts[3] == TEST_BINARY or f"{root}/main.rs" in TEST_BINARY_EXCEPTIONS:
        return root
    return None


def _names_module(repo: Path, candidates: List[str], name: str) -> bool:
    declared = re.compile(rf"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+{re.escape(name)}\s*[;{{]")
    for candidate in candidates:
        try:
            lines = (Path(repo) / candidate).read_text(encoding="utf-8").splitlines()
        except (OSError, UnicodeDecodeError):
            continue
        if any(declared.match(l) for l in lines):
            return True
    return False


PATH_ATTR = re.compile(r'#\[path\s*=\s*"([^"]+)"\s*\]')


def _named_by_path(repo: Path, root: str, path: str) -> bool:
    base = Path(repo) / root
    for declaring in sorted(base.rglob("*.rs")):
        try:
            text = declaring.read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        folder = declaring.parent.relative_to(Path(repo)).as_posix()
        for target in PATH_ATTR.findall(text):
            if posixpath.normpath(posixpath.join(folder, target)) == path:
                return True
    return False


def _unlisted_module(path: str, root: str, repo: Path) -> Found:
    rel = path[len(root) + 1:].split("/")
    stem = rel[-1][:-3]
    if stem == "mod":
        if len(rel) < 2:
            return []
        name, folder = rel[-2], rel[:-2]
    else:
        name, folder = stem, rel[:-1]
    if not folder:
        candidates = [f"{root}/main.rs"]
    else:
        base = "/".join([root] + folder)
        candidates = [f"{base}/mod.rs", "/".join([root] + folder[:-1] + [folder[-1] + ".rs"])]
    if _names_module(repo, candidates, name) or _named_by_path(repo, root, path):
        return []
    return [(1, f"{path} is not named in a mod line of {candidates[0]}: it is never compiled")]


UNSAFE_CRATES = {
    "app": "AppKit, CoreGraphics and LocalAuthentication calls",
    "bridge": "getifaddrs for the addresses the phone bridge listens on",
    "cluster": "a FIFO in the tests of hostile grant files",
    "core": "file locks, the clean-up at exit of tests and owner checks",
    "embed": "memory maps and the GPU calls of the embedding model",
    "engine": "process, socket, file lock and clock system calls",
    "local-api": "the peer's user id, inherited descriptors and spawning",
    "notchlingd": "process facts, signals and disk calls",
    "notchlingd-bots": "process groups and owner checks of bot and check runs",
    "notchlingd-core": "process facts, file locks, owner checks and disk calls",
    "platform": "the operating system layer: FSEvents, power, notifications, sysctl",
    "ptyhost": "the pseudo terminal and its socket",
    "term": "the unix pseudo terminal",
    "transcript": "file checks and memory maps of the search index",
    "work": "process groups and file permissions of check runs",
}
UNSAFE_WORD = re.compile(r"(?<![\w#])unsafe(?!\w)")


def _unsafe_crates(path: str, lines: List[str], repo: Path) -> Found:
    parts = path.split("/")
    if len(parts) < 3 or parts[1] in UNSAFE_CRATES or not any(UNSAFE_WORD.search(l) for l in lines):
        return []
    code, _ = mistakes.code_lines(path, lines)
    return [(i + 1, lines[i].strip()) for i, c in enumerate(code) if UNSAFE_WORD.search(c)]


def _one_test_binary(path: str, lines: List[str], repo: Path) -> Found:
    parts = path.split("/")
    root = _test_bin_root(parts)
    if root is not None:
        if path == f"{root}/main.rs":
            return []
        return _unlisted_module(path, root, repo)
    if path in TEST_BINARY_EXCEPTIONS:
        return []
    return [(1, f"{path} is its own test binary: put it in crates/{parts[1]}/tests/{TEST_BINARY}/ and list it in main.rs")]


RULES: List[Rule] = [
    Rule("LINT-NO-APPLESCRIPT", "No NSAppleScript or osascript (notifications show Script Editor's name)",
         ("crates/**/*.rs",), _code_words("NSAppleScript", "osascript"),
         ("crates/app/src/a.rs", "use osascript::run;\n"),
         ("crates/app/src/a.rs", "// never osascript\n")),
    Rule("LINT-ONE-TEST-BINARY", "A crate has one integration test binary, crates/<crate>/tests/all/main.rs; "
         "a new crates/<crate>/tests/<name>.rs or tests/<dir>/main.rs links the whole crate again",
         ("crates/*/tests/**/*.rs",), _one_test_binary,
         ("crates/engine/tests/new_thing.rs", "#[test]\nfn t() {}\n"),
         ("crates/engine/tests/all/main.rs", "mod new_thing;\n"), exclude=("crates/*/tests/fixtures/**",)),
    Rule("LINT-QUARANTINE-FILE", ".notchling/quarantine.json is a list of tests the merge train can read",
         (quarantine.PATH,), _quarantine_parses,
         (quarantine.PATH, '[{"test": "a", "check": "unit", "reason": "slow"}]\n'),
         (quarantine.PATH, "[]\n"), exclude=()),
    Rule("LINT-GPUI-MACOS-ONLY", "gpui is a dependency only under [target.'cfg(target_os = \"macos\")'.dependencies] "
         "(Linux needs system libraries CI doesn't install yet; Windows is unverified)",
         ("Cargo.toml", "crates/**/Cargo.toml"), _gpui_macos_only,
         ("crates/kit/Cargo.toml", '[dependencies]\ngpui = { version = "=0.2.2", features = ["runtime_shaders"] }\n'),
         ("crates/kit/Cargo.toml", '[target.\'cfg(target_os = "macos")\'.dependencies]\ngpui = { version = "=0.2.2" }\n')),
    Rule("LINT-FILE-SIZE", "Files stay under 1,000 lines",
         ("crates/**", "apps/flutter/lib/**"), _file_size(1000),
         ("crates/app/src/a.rs", "x\n" * 1001), ("crates/app/src/a.rs", "x\n" * 1000)),
    Rule("LINT-FILE-SIZE-WARN", "Files over 600 lines should be split",
         ("crates/**", "apps/flutter/lib/**"), _file_size(600),
         ("crates/app/src/a.rs", "x\n" * 601), ("crates/app/src/a.rs", "x\n" * 600), warn=True),
    Rule("LINT-LOCALE-LITERAL", "In an area that has moved to locales/, words come from a message, not a string literal",
         ("crates/app/src/**/*.rs", "crates/kit/src/**/*.rs", "apps/flutter/lib/**/*.dart"), locale_lint.literal,
         ("crates/app/src/notch/a.rs", 'fn f() { div().child("Reply to Claude") }\n'),
         ("crates/app/src/notch/a.rs", "fn f() { div().child(t::notch::reply()) }\n"),
         exclude=EXCLUDE + ("**/*_tests.rs", "**/tests_*.rs", "**/tests/**", "**/renders*.rs",
                            "crates/app/src/chat/bench_fixture.rs", "crates/app/src/testutil.rs",
                            "apps/flutter/lib/l10n/**", "apps/flutter/lib/core/protocol/generated.dart"),
         probe_files=((locale_lint.AREAS, locale_lint.AREAS_MOVED),)),
    Rule("LINT-LOCALE-CONSENT", "A message that grants, refuses or pairs something belongs in consent.ftl, which the maintainer reviews",
         ("locales/en/**/*.ftl",), locale_lint.consent,
         ("locales/en/mac/chat.ftl", "chat-allow = Allow\n"), ("locales/en/mac/chat.ftl", "chat-reply = Reply\n"),
         exclude=EXCLUDE + ("locales/en/consent.ftl",), warn=True),
    Rule("LINT-LOG-NO-TEXT", "Log kinds hold no free text",
         ("crates/events/src/kinds/**", "crates/**"), _log_no_text,
         ("crates/events/src/kinds/x.rs", "fields { note: String }\n"),
         ("crates/events/src/kinds/x.rs", "fields { n: Count }\n")),
    Rule("LINT-LOG-ONE-WRITER", "Only the log writes logs",
         ("crates/*/src/**",), _log_one_writer,
         ("crates/app/src/x.rs", 'eprintln!("x");\n'),
         ("crates/app/src/x.rs", 'diag!(Level::Warn, "x");\n'),
         exclude=LOG_WRITER_EXCLUDE),
    Rule("LINT-NO-UNBOUNDED-WAIT", "A wait in the daemon or engine has a deadline: use recv_timeout, wait_timeout and a read timeout; "
         "a join, recv or wait without one hung a build 13 hours",
         ("crates/notchlingd*/src/**/*.rs", "crates/engine/src/**/*.rs", "crates/bridge/src/**/*.rs",
          "crates/cluster/src/**/*.rs", "crates/core/src/**/*.rs", "crates/transcript/src/**/*.rs"), _unbounded_wait,
         ("crates/engine/src/x.rs", "fn f() { let v = rx.recv(); }\n"),
         ("crates/engine/src/x.rs", "fn f() { let v = rx.recv_timeout(d); }\n"),
         exclude=TEST_FILES),
    Rule("LINT-NO-PANIC", "The daemon's code cannot panic: return an error, use a default, or for a poisoned lock "
         "unwrap_or_else(|e| e.into_inner()); no .unwrap(), .unwrap_err(), .expect(, .expect_err(, those four passed as "
         "an Option or Result function, panic!, unreachable!, todo! or unimplemented!; a method of your own named "
         "expect or unwrap is flagged too: rename it",
         tuple(f"crates/{c}/src/**/*.rs" for c in ("notchlingd*", "engine", "cluster", "core", "transcript", "work", "local-api")), panic_lint.no_panic,
         ("crates/engine/src/x.rs", "fn f(m: &Mutex<u8>) { let g = m.lock().unwrap(); }\n"),
         ("crates/engine/src/x.rs", "fn f(m: &Mutex<u8>) { let g = m.lock().unwrap_or_else(|e| e.into_inner()); }\n"),
         exclude=TEST_FILES),
    Rule("LINT-UNSAFE-CRATES", "unsafe stays in the crates that need it: write it in one of those, or add the crate and "
         "its reason to UNSAFE_CRATES in tools/guard/guard/lint.py",
         ("crates/**/*.rs",), _unsafe_crates,
         ("crates/events/src/x.rs", "fn f() { unsafe { g() } }\n"),
         ("crates/platform/src/x.rs", "fn f() { unsafe { g() } }\n"),
         exclude=EXCLUDE),
    Rule("LINT-CLAUDE-FILE-PARSE", "A file Claude Code rewrites in place (sessions/<pid>.json, jobs/<id>/state.json) is read with "
         "parse_object or parse_leading, never a strict serde_json parse: a shorter rewrite leaves stray closing braces; "
         "a file that names one has no strict parse at all",
         ("crates/**/*.rs",), _claude_file_parse,
         ("crates/engine/src/x.rs", 'fn f(d: &Path) { let p = d.join("sessions").join("1.json"); let v: Value = serde_json::from_slice(&read(p)).unwrap(); }\n'),
         ("crates/engine/src/x.rs", 'fn f(d: &Path) { let p = d.join("sessions").join("1.json"); let v = parse_object(&read(p)); }\n'),
         exclude=TEST_FILES + ("crates/core/src/guard/**",)),
    Rule("LINT-TEST-REAL-STATE", "A test never touches the real Keychain, ssh, gh or the real ~/.claude, ~/.codex and ~/.gemini: "
         "no SystemSecurity, no Command::new of security, ssh or gh, and no home_dir or $HOME read next to those folders; "
         "pass a temp root and a fake runner",
         ("crates/**/*.rs",), _test_real_state,
         ("crates/engine/src/x_tests.rs", 'fn t() { let out = Command::new("ssh").arg("host").output(); }\n'),
         ("crates/engine/src/x_tests.rs", 'fn t() { let out = Runner::scripted().run("ssh host"); }\n'),
         exclude=EXCLUDE),
    Rule("LINT-NO-COMMENTS", "No comments in code, doc comments included: what a change could break goes in the notes, "
         "not in the source (the same scan as python3 tools/strip_comments.py --check)",
         ("crates/**/*.rs", "apps/flutter/lib/**/*.dart", "apps/flutter/test/**/*.dart", "tools/**/*.py", "tools/**/*.sh", "*.sh"),
         _no_comments,
         ("crates/app/src/a.rs", "// note\nfn f() {}\n"),
         ("crates/app/src/a.rs", "fn f() { let s = \"// not one\"; }\n"),
         exclude=()),
    Rule("LINT-USER-CONFIG-WRITE", "A config file another tool owns (~/.claude/settings.json, ~/.claude.json, ~/.codex, "
         "~/.gemini) is written with notchling_platform::files::write_private, never fs::write, File::create or "
         "a plain write and fs::rename: those replace a symlink with a file and lose its 0600 mode",
         ("crates/**/*.rs",), _user_config_write,
         ("crates/engine/src/x.rs", 'fn f(home: &Path, text: &str) { std::fs::write(home.join(".claude.json"), text).ok(); }\n'),
         ("crates/engine/src/x.rs", 'fn f(home: &Path, text: &str) { '
          'notchling_platform::files::write_private(&home.join(".claude.json"), text.as_bytes()).ok(); }\n'),
         exclude=TEST_FILES + (CONFIG_WRITER,)),
    Rule("LINT-TAUTOLOGICAL-TEST", "A test can fail: no assert_eq or assert_ne of two identical sides, no assert!(true) "
         "or assert!(x || !x), no test that calls nothing, and no assert_eq of a constant against the literal it was "
         "just bound to",
         ("crates/**/*.rs",), _tautological_test,
         ("crates/engine/src/x_tests.rs", "#[test]\nfn t() {\n    let x = 1;\n    assert_eq!(x, x);\n}\n"),
         ("crates/engine/src/x_tests.rs", "#[test]\nfn t() {\n    let x = parse(\"1\");\n    assert_eq!(x, 1);\n}\n"),
         exclude=EXCLUDE + ("crates/**/fixtures/**",)),
    Rule("LINT-UNIX-ONLY", "A unix-only API (std::os::unix, std::os::fd, tokio's Unix sockets, nix, unix-only libc calls) "
         "sits inside a cfg(unix) item, module or file: Windows CI finds it an hour later",
         ("crates/**/*.rs",), platform_lint.unix_only,
         ("crates/engine/src/x.rs", "use std::os::unix::fs::PermissionsExt;\n"),
         ("crates/engine/src/x.rs", "#[cfg(unix)]\nuse std::os::unix::fs::PermissionsExt;\n"),
         exclude=EXCLUDE + ("crates/**/fixtures/**",)),
    Rule("LINT-TEST-ABS-PATH", "A test builds paths under a temp root, never from a literal starting with / "
         "(Path::new(\"/x\"), PathBuf::from(\"/x\"), .join(\"/x\"), \"/tmp/...\"): on Windows it is not absolute",
         TEST_ONLY_FILES, platform_lint.test_abs_path,
         ("crates/engine/src/x_tests.rs", 'fn t() { let p = Path::new("/tmp/a"); }\n'),
         ("crates/engine/src/x_tests.rs", 'fn t() { let p = dir.path().join("a"); let s = "/compact"; }\n'),
         exclude=EXCLUDE + ("crates/**/fixtures/**", "**/testutil.rs", "**/test_support.rs")),
]

GUARD_RULES: List[Rule] = [
    Rule("GUARD-TOOL-BRANCH", "A branch on a tool's name goes in that tool's adapter (its folder, a file named for it, "
         "or crates/engine/src/contract/); a feature calls one engine capability. Counted per reference in each file; "
         "the count only shrinks",
         ("crates/**/*.rs",), _tool_branch,
         ("crates/app/src/chat/x.rs", "fn f(t: Tool) -> u8 { match t { Tool::Codex => 1, _ => 0 } }\n"),
         ("crates/app/src/chat/x.rs", "fn f(t: Tool) -> u8 { provider(t).limit() }\n"),
         exclude=EXCLUDE + NEUTRAL_TEST_FILES + ("crates/engine/src/contract/**", "crates/transcript/src/tool.rs")),
    Rule("GUARD-FORGE", "GitHub is reached only through the GitHub forge adapter (forge/github/): no gh command, GH_ variable, "
         "api.github.com or github.com URL elsewhere. Counted per reference in each file; the count only shrinks",
         ("crates/**/*.rs",), _forge_call,
         ("crates/notchlingd/src/x.rs", 'fn f() { let out = Command::new("gh").args(["pr", "list"]).output(); }\n'),
         ("crates/notchlingd/src/x.rs", "fn f(forge: &dyn Forge) { let prs = forge.pull_requests(); }\n"),
         exclude=EXCLUDE + NEUTRAL_TEST_FILES + FORGE_ADAPTER),
    Rule("GUARD-FEATURE-COVERAGE", "Each provider folder in crates/engine/src/contract/ has a support.rs that keeps "
         "#![deny(clippy::wildcard_enum_match_arm)] and never loosens it, so clippy refuses a catch-all arm and a new "
         "capability needs a row for every tool",
         COVERAGE_FILES, _coverage_kept,
         ("crates/engine/src/contract/codex/support.rs",
          "use crate::contract::{Capability, Support};\n\npub fn support(c: Capability) -> Support {\n"
          "    match c {\n        _ => Support::gap(\"later\"),\n    }\n}\n"),
         ("crates/engine/src/contract/codex/support.rs",
          "#![deny(clippy::wildcard_enum_match_arm)]\n\nuse crate::contract::{Capability, Support};\n\n"
          "pub fn support(c: Capability) -> Support {\n    match c {\n        Capability::SessionList => Support::native(\"x\"),\n"
          "    }\n}\n")),
]

ALL_RULES: List[Rule] = RULES + GUARD_RULES


def rule(rule_id: str) -> Rule:
    return next(r for r in ALL_RULES if r.id == rule_id)


def _tracked(repo: Path) -> List[str]:
    out = subprocess.run(["git", "-C", str(repo), "ls-files", "-z"], check=True, capture_output=True).stdout
    return [p for p in out.decode("utf-8", errors="replace").split("\0") if p]


def run(repo: Path, paths: Optional[List[str]] = None) -> List[Violation]:
    found: List[Violation] = []
    for path in paths if paths is not None else _tracked(repo):
        rules = [r for r in ALL_RULES if r.applies(path)]
        if not rules:
            continue
        try:
            lines = (Path(repo) / path).read_text(encoding="utf-8").splitlines()
        except (OSError, UnicodeDecodeError):
            continue
        for r in rules:
            for line_no, text in r.check(path, lines, Path(repo)):
                found.append(Violation(r.id, path, line_no, text, r.warn))
    return found


def fingerprint(v: Violation) -> str:
    return f"{v.rule}|{v.path}|{' '.join(v.text.split())}"


def new_violations(found: List[Violation], baseline: List[str]) -> List[Violation]:
    left = Counter(baseline)
    out = []
    for v in found:
        fp = fingerprint(v)
        if left[fp] > 0:
            left[fp] -= 1
        else:
            out.append(v)
    return out


def report_new(new: List[Violation], found: List[Violation]) -> None:
    shown = set()
    for v in new:
        if v.rule not in PER_FILE_RULES:
            print(f"{v.path}:{v.line}: {v.rule} {rule(v.rule).why}")
            continue
        if (v.rule, v.path) in shown:
            continue
        shown.add((v.rule, v.path))
        lines = dict.fromkeys(str(f.line) for f in found if f.rule == v.rule and f.path == v.path)
        print(f"{v.path}:{v.line}: {v.rule} {rule(v.rule).why} (in this file on lines {', '.join(lines)})")


def stale_counts(found: List[Violation], baseline: List[str]) -> List[str]:
    now = Counter(fingerprint(v) for v in found if v.rule in NO_FREE_SLOT_RULES)
    out = []
    for fp, n in sorted(Counter(baseline).items()):
        parts = fp.split("|")
        if parts[0] in NO_FREE_SLOT_RULES and len(parts) > 2 and now[fp] < n:
            out.append(f"GUARD-BASELINE: {parts[1]} has {now[fp]} {parts[0]} now and {n} in the baseline; "
                       "run python3 -m guard lint --update-baseline to shrink it")
    return out


def read_baseline(path: Path) -> List[str]:
    return json.loads(path.read_text())["entries"] if path.exists() else []


def write_baseline(path: Path, entries: List[str]) -> None:
    _save_baseline(path, sorted(entries))


def _save_baseline(path: Path, entries: List[str]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps({
        "_comment": "Generated by python3 -m guard lint. Existing violations; it may only shrink "
                    "(python3 -m guard lint --update-baseline). Changing it is a protected change.",
        "entries": entries,
    }, indent=1, ensure_ascii=False) + "\n")


def _rule_at_base(repo: Path, rule_id: str) -> Optional[bool]:
    shown = subprocess.run(["git", "-C", str(repo), "show", f"{BASE_REF}:{GUARD_SOURCE}"], capture_output=True)
    if shown.returncode != 0:
        return None
    source = shown.stdout.decode("utf-8", errors="replace")
    return re.search(rf'\bRule\(\s*"{re.escape(rule_id)}"', source) is not None


def add_rule_entries(repo: Path, rule_id: str, errors: List[Violation]) -> int:
    path = Path(repo) / BASELINE
    if not any(r.id == rule_id and not r.warn for r in ALL_RULES):
        print(f"GUARD-BASELINE: {rule_id} is not a lint rule that fails")
        return 1
    if not path.exists():
        print(f"GUARD-BASELINE: there is no {BASELINE} yet (--write-baseline)")
        return 1
    baseline = read_baseline(path)
    if any(e.split("|", 1)[0] == rule_id for e in baseline):
        print(f"GUARD-BASELINE: {rule_id} already has entries; they can only shrink (--update-baseline)")
        return 1
    known = _rule_at_base(repo, rule_id)
    if known is None:
        print(f"GUARD-BASELINE: cannot read {GUARD_SOURCE} on {BASE_REF} to see that {rule_id} is new (git fetch)")
        return 1
    if known:
        print(f"GUARD-BASELINE: {rule_id} is already on {BASE_REF}; its entries can only shrink (--update-baseline)")
        return 1
    added = sorted(fingerprint(v) for v in errors if v.rule == rule_id)
    at = next((i for i, e in enumerate(baseline) if e.split("|", 1)[0] > rule_id), len(baseline))
    _save_baseline(path, baseline[:at] + added + baseline[at:])
    print(f"baseline: added {len(added)} {rule_id}")
    return 0


def main(repo: Path, write_new: bool = False, update: bool = False, show_warnings: bool = False,
         add_rule: Optional[str] = None) -> int:
    found = run(repo)
    errors = [v for v in found if not v.warn]
    warnings = [v for v in found if v.warn]
    path = Path(repo) / BASELINE
    if write_new:
        if path.exists():
            print(f"GUARD-BASELINE: {BASELINE} already exists; it can only shrink (--update-baseline)")
            return 1
        write_baseline(path, [fingerprint(v) for v in errors])
        counts = Counter(v.rule for v in errors)
        print(f"wrote {BASELINE}: " + ", ".join(f"{k} {n}" for k, n in sorted(counts.items())))
        return 0
    if add_rule:
        return add_rule_entries(Path(repo), add_rule, errors)
    baseline = read_baseline(path)
    new = new_violations(errors, baseline)
    if update:
        if new:
            for v in new:
                print(f"{v.path}:{v.line}: {v.rule} {rule(v.rule).why}")
            print("GUARD-BASELINE: the baseline can only shrink; fix these instead")
            return 1
        kept = Counter(fingerprint(v) for v in errors) & Counter(baseline)
        write_baseline(path, list(kept.elements()))
        print(f"baseline: {len(baseline)} → {sum(kept.values())}")
        return 0
    report_new(new, errors)
    stale = stale_counts(errors, baseline)
    for problem in stale:
        print(problem)
    if show_warnings:
        for v in warnings:
            print(f"{v.path}: warning {v.rule} {rule(v.rule).why}")
    print(f"lint: {len(new)} new, {len(errors) - len(new)} in the baseline, {len(warnings)} warnings")
    extra = protocol_additive.check(Path(repo)) + apponly.check(Path(repo))
    for problem in extra:
        print(problem)
    return 1 if new or extra or stale else 0
