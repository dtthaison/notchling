#!/usr/bin/env python3
import argparse
import json
import re
import sys
from pathlib import Path

NAME = "all"
SEPARATE = ("globals",)
MOD_DECL = re.compile(r"^(?P<pre>(?:#\[[^\n]*\]\s*\n)*)(?P<vis>pub(?:\([a-z]+\))?\s+)?mod\s+(?P<name>[A-Za-z_][A-Za-z0-9_]*)\s*;[ \t]*$", re.M)
INCLUDE = re.compile(r'(include_(?:str|bytes)!\s*\(\s*|include!\s*\(\s*|#\[path\s*=\s*)"(?P<p>[^"]+)"')
CRATE_REF = re.compile(r"\bcrate::(?P<n>[A-Za-z_][A-Za-z0-9_]*)")
BASELINE = "tools/guard/lint-baseline.json"
DOC_GLOBS = ("docs/*.md", "docs/perf/*.md", "crates/*/AGENTS.md", "tools/AGENTS.md", "README.md", "CONTRIBUTING.md")


def top_files(tests: Path, keep):
    return sorted(p for p in tests.glob("*.rs") if p.is_file() and p.name not in keep)


def hoisted_names(files):
    seen = {}
    for f in files:
        for m in MOD_DECL.finditer(f.read_text(encoding="utf-8")):
            if "path" in m.group("pre"):
                continue
            seen.setdefault(m.group("name"), set()).add(f.stem)
    return {n for n, users in seen.items() if len(users) > 1}


def shift_path(p: str) -> str:
    if p.startswith("/"):
        return p
    return "../" + p


def rewrite(text: str, module: str, hoisted, tests: Path, moved_dirs: set):
    def decl(m):
        name = m.group("name")
        pre = m.group("pre")
        if "path" in pre:
            return m.group(0)
        if name in hoisted:
            return f"use crate::{name};"
        for cand in (f"{name}/mod.rs", f"{name}.rs"):
            if (tests / cand).exists() and (tests / name).is_dir():
                moved_dirs.add(name)
                return f'{pre}#[path = "{cand}"]\n{m.group(0)[len(pre):]}'
            if (tests / cand).exists():
                return m.group(0)
        return m.group(0)

    def inc(m):
        p = m.group("p")
        if p.endswith(".rs") and not p.startswith("..") and not p.startswith("/") and m.group(1).startswith("#[path"):
            first = p.split("/")[0]
            if (tests / first).is_dir():
                moved_dirs.add(first)
            return m.group(0)
        return m.group(0).replace(f'"{p}"', f'"{shift_path(p)}"')

    text = MOD_DECL.sub(decl, text)
    text = INCLUDE.sub(inc, text)

    def cref(m):
        n = m.group("n")
        if n in hoisted or n == module:
            return m.group(0)
        return f"crate::{module}::{n}"

    return CRATE_REF.sub(cref, text)


def fold(repo: Path, crate: str, keep=(), name: str = NAME, docs: bool = True):
    tests = repo / "crates" / crate / "tests"
    files = top_files(tests, set(keep))
    bins = sorted(d for d in tests.iterdir() if d.is_dir() and d.name not in (name, *SEPARATE) and (d / "main.rs").is_file() and d.name not in keep)
    if not files and not bins:
        return {"moved": [], "dirs": []}
    target = tests / name
    if target.exists():
        raise SystemExit(f"{target} exists")
    hoisted = hoisted_names(files)
    moved_dirs = set()
    out_texts = {}
    for f in files:
        out_texts[f.name] = rewrite(f.read_text(encoding="utf-8"), f.stem, hoisted, tests, moved_dirs)
    for h in hoisted:
        moved_dirs.add(h)
    target.mkdir()
    renames = {}
    for d in bins:
        text = rewrite((d / "main.rs").read_text(encoding="utf-8"), d.name, hoisted, d, set())
        (d / "main.rs").write_text(text, encoding="utf-8")
        (d / "main.rs").rename(d / "mod.rs")
        d.rename(target / d.name)
        renames[f"crates/{crate}/tests/{d.name}/main.rs"] = f"crates/{crate}/tests/{name}/{d.name}/mod.rs"
    for f in files:
        dest = target / f.name
        dest.write_text(out_texts[f.name], encoding="utf-8")
        f.unlink()
        renames[f"crates/{crate}/tests/{f.name}"] = f"crates/{crate}/tests/{name}/{f.name}"
    for d in sorted(moved_dirs):
        src = tests / d
        if src.is_dir():
            src.rename(target / d)
            renames[f"crates/{crate}/tests/{d}/"] = f"crates/{crate}/tests/{name}/{d}/"
        elif (tests / f"{d}.rs").is_file():
            (tests / f"{d}.rs").rename(target / f"{d}.rs")
    lines = [f"mod {h};" for h in sorted(hoisted)] + sorted([f"mod {f.stem};" for f in files] + [f"mod {d.name};" for d in bins])
    (target / "main.rs").write_text("\n".join(lines) + "\n", encoding="utf-8")
    update_baseline(repo, renames)
    if docs:
        update_docs(repo, crate, renames)
    return {"moved": [f.name for f in files] + [d.name + "/" for d in bins], "dirs": sorted(moved_dirs), "hoisted": sorted(hoisted)}


def swap(text: str, renames: dict) -> str:
    for old in sorted(renames, key=len, reverse=True):
        new = renames[old]
        text = re.sub(re.escape(old) + (r"(?=[^\w]|$)" if not old.endswith("/") else ""), new, text)
    return text


def update_baseline(repo: Path, renames: dict):
    path = repo / BASELINE
    if not path.is_file():
        return
    data = json.loads(path.read_text())
    changed = False
    entries = []
    for e in data["entries"]:
        parts = e.split("|", 2)
        if len(parts) == 3 and parts[1] in renames:
            parts[1] = renames[parts[1]]
            changed = True
        elif len(parts) == 3:
            for old, new in renames.items():
                if old.endswith("/") and parts[1].startswith(old):
                    parts[1] = new + parts[1][len(old):]
                    changed = True
                    break
        entries.append("|".join(parts))
    if changed:
        data["entries"] = sorted(entries)
        path.write_text(json.dumps(data, indent=1, ensure_ascii=False) + "\n")


def update_docs(repo: Path, crate: str, renames: dict):
    seen = set()
    for g in DOC_GLOBS:
        for p in sorted(repo.glob(g)):
            if p in seen or not p.is_file():
                continue
            seen.add(p)
            text = p.read_text(encoding="utf-8")
            new = swap(text, renames)
            if new != text:
                p.write_text(new, encoding="utf-8")


SERIAL_STATIC = re.compile(r"^static SERIAL: Mutex<\(\)> = Mutex::new\(\(\)\);\n", re.M)
SERIAL_USE = re.compile(r"(?<![:\w])SERIAL\.lock\(\)")
LOCK_LINE = "    let _serial = crate::SERIAL.lock().unwrap_or_else(|e| e.into_inner());"


def drop_mutex_import(text: str) -> str:
    if len(re.findall(r"\bMutex\b", text)) != len(re.findall(r"^use [^\n]*\bMutex\b[^\n]*$", text, re.M)):
        return text
    text = re.sub(r"^use std::sync::Mutex;\n", "", text, flags=re.M)
    text = re.sub(r"(use std::sync::\{[^}\n]*?)\bMutex,\s*", r"\1", text)
    text = re.sub(r"(use std::sync::\{[^}\n]*?),\s*Mutex\b", r"\1", text)
    return text


def serialise(text: str) -> str:
    text = SERIAL_STATIC.sub("", text)
    text = SERIAL_USE.sub("crate::SERIAL.lock()", text)
    lines = text.split("\n")
    out = []
    i = 0
    while i < len(lines):
        out.append(lines[i])
        if lines[i].startswith("#[test]") or lines[i].startswith("#[tokio::test"):
            j = i + 1
            while not lines[j].rstrip().endswith("{"):
                out.append(lines[j])
                j += 1
            out.append(lines[j])
            if "SERIAL" not in lines[j + 1] and "serial()" not in lines[j + 1]:
                out.append(LOCK_LINE)
            i = j
        i += 1
    return drop_mutex_import("\n".join(out))


def split_globals(repo: Path, crate: str, files, name: str = NAME, into: str = "globals"):
    tests = repo / "crates" / crate / "tests"
    src, dst = tests / name, tests / into
    dst.mkdir(exist_ok=True)
    renames = {}
    for f in files:
        text = serialise((src / f).read_text(encoding="utf-8"))
        (dst / f).write_text(text, encoding="utf-8")
        (src / f).unlink()
        renames[f"crates/{crate}/tests/{name}/{f}"] = f"crates/{crate}/tests/{into}/{f}"
    main = (src / "main.rs").read_text(encoding="utf-8")
    uses_common = any(re.search(r"\bcommon\b", (dst / f).read_text(encoding="utf-8")) for f in files)
    for f in files:
        main = main.replace(f"mod {Path(f).stem};\n", "")
    (src / "main.rs").write_text(main, encoding="utf-8")
    head = "use std::sync::Mutex;\n\n"
    if uses_common and (src / "common").is_dir():
        head += f'#[path = "../{name}/common/mod.rs"]\nmod common;\n\n'
    head += "pub static SERIAL: Mutex<()> = Mutex::new(());\n\n"
    (dst / "main.rs").write_text(head + "".join(f"mod {Path(f).stem};\n" for f in sorted(files)), encoding="utf-8")
    update_baseline(repo, renames)
    update_docs(repo, crate, renames)
    return renames


def crates_with_tests(repo: Path):
    return sorted(p.parent.parent.name for p in (repo / "crates").glob("*/tests/*.rs"))


def main(argv=None):
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", default=".")
    ap.add_argument("--crate", action="append", required=True)
    ap.add_argument("--keep", action="append", default=[])
    ap.add_argument("--name", default=NAME)
    ap.add_argument("--no-docs", action="store_true")
    ap.add_argument("--globals", default="")
    a = ap.parse_args(argv)
    root = Path(a.root)
    if a.globals:
        split_globals(root, a.crate[0], [f for f in a.globals.split(",") if f], a.name)
        return 0
    for c in a.crate:
        r = fold(root, c, a.keep, a.name, not a.no_docs)
        print(f"{c}: {len(r['moved'])} files, dirs {r['dirs']}, hoisted {r.get('hoisted', [])}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
