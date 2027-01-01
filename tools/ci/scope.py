import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

FULL = None

PREFIX_FULL = (
    "vendor/",
    "protocol/",
    "locales/",
    ".cargo/",
    ".config/",
    "tools/ci/",
)

EXACT_FULL = {
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "rust-toolchain",
    "deny.toml",
    "clippy.toml",
    ".clippy.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
    ".github/workflows/rust.yml",
}

OWNERS = {
    "assets/": ["notchling-app", "notchling-kit"],
    "CHANGELOG.md": ["notchling-engine"],
    "docs/log-kinds.md": ["notchling-events"],
    "docs/provider-matrix.md": ["notchling-engine"],
    "docs/agent-paths.md": ["notchling-notchlingd"],
    "perf-budgets.toml": ["notchling-notchlingd"],
    ".notchling/delivery.json": ["notchling-engine"],
    "tools/guard/zones.json": ["notchling-engine", "notchling-notchlingd-bots", "notchling-notchlingd"],
    "tools/agents/check_here.py": ["notchling-notchlingd-bots"],
    "tools/agents/check_runner.py": ["notchling-notchlingd-bots"],
    "tools/bots/replay/": ["notchling-notchlingd-bots"],
    "tools/locale/tests/": ["notchling-locale"],
    "tools/embed-eval/data/": ["notchling-embed", "notchling-engine", "notchling-transcript"],
}


READERS = {
    "crates/notchlingd/tests/fixtures/": ["notchling-notchlingd-core"],
    "crates/app/fixtures/": ["notchling-bridge", "notchling-engine"],
    "crates/engine/tests/fixtures/": ["notchling-transcript"],
    "crates/core/src/settings/keys/": ["notchling-events"],
}

SUITE_READERS = {
    "": ["guard"],
    ".github/": ["agents", "release"],
    ".notchling/": ["ci"],
    "ARCHITECTURE.md": ["agents"],
    "Cargo.toml": ["ci"],
    "crates/": ["ci"],
    "crates/bridge/src/": ["protocol"],
    "crates/work/src/checks/check_box.sb": ["agents"],
    "docs/goals.md": ["agents"],
    "docs/rules.md": ["agents"],
    "locales/": ["locale"],
    "protocol/": ["protocol"],
}


def owners_of(path):
    for key, names in OWNERS.items():
        if path == key or (key.endswith("/") and path.startswith(key)):
            return names
    return None


def affects_rust(path):
    if path in EXACT_FULL or path.startswith(PREFIX_FULL) or os.path.basename(path) == "Cargo.toml":
        return True
    if path.startswith("crates/") or owners_of(path) is not None:
        return True
    return False


def workspace(metadata):
    root = metadata["workspace_root"].rstrip("/")
    members = set(metadata["workspace_members"])
    by_name = {}
    dirs = {}
    for pkg in metadata["packages"]:
        if pkg["id"] not in members:
            continue
        by_name[pkg["name"]] = pkg
        manifest = pkg["manifest_path"]
        if not manifest.startswith(root + "/"):
            raise ValueError("package outside the workspace root")
        rel = manifest[len(root) + 1 :]
        dirs[os.path.dirname(rel)] = pkg["name"]
    return by_name, dirs


def reverse_closure(by_name, start):
    reverse = {name: set() for name in by_name}
    for name, pkg in by_name.items():
        for dep in pkg.get("dependencies", []):
            if dep["name"] in by_name:
                reverse[dep["name"]].add(name)
    seen = set(start)
    todo = list(start)
    while todo:
        for user in reverse[todo.pop()]:
            if user not in seen:
                seen.add(user)
                todo.append(user)
    return seen


def package_of(path, dirs):
    best = None
    for d, name in dirs.items():
        if d and path.startswith(d + "/") and (best is None or len(d) > len(best[0])):
            best = (d, name)
    return best[1] if best else None


def named(files, metadata):
    by_name, dirs = workspace(metadata)
    changed, wide = set(), False
    for path in files:
        owned = owners_of(path)
        if path in EXACT_FULL or path.startswith(PREFIX_FULL) or os.path.basename(path) == "Cargo.toml":
            wide = True
            names = [package_of(path, dirs)]
        elif owned is not None:
            names = owned
        else:
            readers = [names for prefix, names in READERS.items() if path.startswith(prefix)]
            names = [package_of(path, dirs), *(name for names in readers for name in names)]
        wide |= any(name not in by_name for name in names)
        changed.update(name for name in names if name in by_name)
    return by_name, changed, wide


def plan(files, metadata):
    files = [f for f in files if f]
    if not files:
        return True, FULL
    relevant = [f for f in files if affects_rust(f)]
    if not relevant:
        return False, FULL
    by_name, changed, wide = named(relevant, metadata)
    return True, FULL if wide else sorted(reverse_closure(by_name, changed))


def names_file(suite, name):
    if suite.name == os.path.splitext(name)[0].replace("-", "_"):
        return True
    return any(name in test.read_text(encoding="utf-8", errors="replace") for test in suite.glob("tests/**/*.py"))


def suites_of(files, root="."):
    suites = sorted(tests.parent for tests in Path(root, "tools").glob("*/tests"))
    owned = set()
    for path in files:
        folder, _, rest = path.partition("/")
        name, inner, _ = rest.partition("/")
        if folder == "tools" and inner:
            owned.add(name)
        elif folder == "tools" and name and not name.endswith(".md"):
            owned.update(suite.name for suite in suites if names_file(suite, name))
        elif folder != "tools":
            owned.update(name for prefix, names in SUITE_READERS.items() if path.startswith(prefix) for name in names)
    return [suite.name for suite in suites if suite.name in owned]


def check(files, metadata):
    by_name, changed, wide = named([f for f in files if affects_rust(f)], metadata)
    users = {name for name, pkg in by_name.items() if any(d["name"] in changed for d in pkg.get("dependencies", []))}
    crates = sorted(changed | users)
    return {"crates": crates, "suites": suites_of(files), "wide": wide, "all": len(crates) == len(by_name)}


SYSTEMS = ["macos-latest", "ubuntu-latest", "windows-latest"]

BUILD_PREFIX = ("vendor/", ".cargo/", "crates/platform/")

BUILD_EXACT = {"Cargo.lock", "rust-toolchain.toml", "rust-toolchain"}

BUILD_NAMES = {"Cargo.toml", "build.rs"}

MACOS_PREFIX = ("crates/app/", "locales/", "assets/")

MACOS_EXACT = {".github/workflows/rust.yml"}

MACOS_WORDS = ("target_os", "gpui")

WINDOWS_WORDS = ("std::os::windows", "std::os::unix")

CFG_START = re.compile(r"\bcfg(?:_attr)?!?\s*\(")

SYSTEM_WORD = re.compile(r"\b(?:unix|windows)\b")

WINDOWS_TARGET = re.compile(r'\btarget_family\b|\btarget_os\s*=\s*"windows"')


def cfg_bodies(text):
    for match in CFG_START.finditer(text):
        depth = 1
        i = match.end()
        while i < len(text) and depth:
            depth += {"(": 1, ")": -1}.get(text[i], 0)
            i += 1
        yield text[match.end() : i - 1]


def names_a_system(text):
    return bool(WINDOWS_TARGET.search(text)) or any(SYSTEM_WORD.search(body) for body in cfg_bodies(text))


def macos_text(text):
    return any(w in text for w in MACOS_WORDS) or names_a_system(text)


def windows_text(text):
    return any(w in text for w in WINDOWS_WORDS) or names_a_system(text)


def build_file(path):
    return path in BUILD_EXACT or path.startswith(BUILD_PREFIX) or os.path.basename(path) in BUILD_NAMES


def git(*args):
    return subprocess.run(["git", *args], capture_output=True)


def file_text(rev, path):
    if git("rev-parse", "--verify", "--quiet", rev + "^{commit}").returncode != 0:
        raise RuntimeError("no commit " + rev)
    if git("cat-file", "-e", "%s:%s" % (rev, path)).returncode != 0:
        return None
    out = git("cat-file", "blob", "%s:%s" % (rev, path))
    if out.returncode != 0:
        raise RuntimeError("git cat-file failed for %s:%s" % (rev, path))
    return out.stdout.decode("utf-8", "replace")


def git_texts(base):
    def texts(path):
        return [t for t in (file_text("HEAD", path), file_text(base, path)) if t is not None]

    return texts


def mentions(path, texts, test):
    return path.endswith(".rs") and any(test(t) for t in texts(path))


def macos_reason(files, texts=lambda path: []):
    for path in files:
        if build_file(path) or path in MACOS_EXACT or path.startswith(MACOS_PREFIX):
            return path
    for path in files:
        if mentions(path, texts, macos_text):
            return path
    return None


def windows_reason(files, texts=lambda path: []):
    for path in files:
        if build_file(path):
            return path
    for path in files:
        if mentions(path, texts, windows_text):
            return path
    return None


def systems(event, run, base, files_from, texts=None):
    if event != "pull_request":
        return list(SYSTEMS), "every system"
    if not run:
        return ["ubuntu-latest"], "no tests"
    try:
        files = [f for f in (read_files(files_from) if files_from else changed_files(base)) if f]
        if not files:
            return ["macos-latest", "ubuntu-latest"], "macOS too: empty diff"
        texts = texts or git_texts(base)
        mac = macos_reason(files, texts)
        win = windows_reason(files, texts)
    except Exception as exc:
        return list(SYSTEMS), "macOS and Windows too: unsure (%s)" % type(exc).__name__
    oses = ["ubuntu-latest"]
    why = []
    if mac is not None:
        oses.insert(0, "macos-latest")
        why.append("macOS too: " + mac)
    if win is not None:
        oses.append("windows-latest")
        why.append("Windows too: " + win)
    return oses, "; ".join(why) or "Linux only"


def cargo_args(packages):
    if packages is FULL:
        return "--workspace"
    return " ".join("-p " + name for name in packages)


def changed_files(base):
    out = subprocess.run(
        ["git", "diff", "--name-only", "-z", "--no-renames", base, "HEAD"],
        check=True,
        capture_output=True,
    ).stdout
    return [p.decode("utf-8") for p in out.split(b"\0") if p]


def read_files(path):
    with open(path, "rb") as fh:
        data = fh.read()
    sep = b"\0" if b"\0" in data else b"\n"
    return [p.decode("utf-8") for p in data.split(sep) if p]


def load_metadata(path):
    if path:
        with open(path) as fh:
            return json.load(fh)
    out = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(out)


def decide(event, base, files_from, metadata_from):
    if event != "pull_request":
        return True, FULL, "not a pull request: full workspace"
    try:
        files = read_files(files_from) if files_from else changed_files(base)
        run, packages = plan(files, load_metadata(metadata_from))
    except Exception as exc:
        return True, FULL, "unsure (%s): full workspace" % type(exc).__name__
    if not run:
        return False, FULL, "no file can affect Rust: skipped (%d files)" % len(files)
    if packages is FULL:
        return True, FULL, "full workspace (%d files)" % len(files)
    return True, packages, "crates: " + ", ".join(packages)


def valid_args(args):
    parts = args.split()
    if args == "--workspace":
        return True
    return bool(parts) and len(parts) % 2 == 0 and all(
        parts[i] == "-p" and parts[i + 1].replace("-", "").replace("_", "").isalnum()
        for i in range(0, len(parts), 2)
    )


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--event", default=os.environ.get("EVENT", ""))
    ap.add_argument("--base", default="HEAD^1")
    ap.add_argument("--files-from")
    ap.add_argument("--metadata")
    ap.add_argument("--check", action="store_true")
    ns = ap.parse_args(argv)
    if ns.check:
        files = [f for f in (read_files(ns.files_from) if ns.files_from else changed_files(ns.base)) if f]
        if not files:
            return 1
        print(json.dumps(check(files, load_metadata(ns.metadata)), separators=(",", ":")))
        return 0
    run, packages, why = decide(ns.event, ns.base, ns.files_from, ns.metadata)
    args = cargo_args(packages)
    if not valid_args(args):
        run, args, why = True, "--workspace", "unsure: full workspace"
    oses, where = systems(ns.event, run, ns.base, ns.files_from)
    print(why, file=sys.stderr)
    print(where, file=sys.stderr)
    print("run=" + ("true" if run else "false"))
    print("args=" + args)
    print("systems=" + json.dumps(oses, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    sys.exit(main())
