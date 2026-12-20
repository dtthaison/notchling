#!/usr/bin/env python3
import argparse
import json
import os
import posixpath
import re
import subprocess
import sys
from pathlib import Path

SRC = "crates/notchlingd/src"
MIN_FILES = 5
LIST_FILE = "modules"
KEEP_AT_ROOT = ("lib", "main")
BASELINE = "tools/guard/lint-baseline.json"
JSON_LISTS = ("tools/guard/unbounded-wait-allow.json", "tools/guard/claude-file-parse-allow.json")
DOC_FILES = ("docs/feature-map.md", "docs/rules.md", "ARCHITECTURE.md")
MOD_DECL = re.compile(
    r"^(?P<attrs>(?:[ \t]*#\[[^\n]*\][ \t]*\n)*)(?P<vis>pub(?:\([a-z]+\))?[ \t]+)?mod[ \t]+(?P<name>[A-Za-z_][A-Za-z0-9_]*)[ \t]*;[ \t]*\n",
    re.M,
)
PATH_LITERAL = re.compile(
    r'(?P<head>include_(?:str|bytes)!\s*\(\s*|include!\s*\(\s*|#\[path\s*=\s*)"(?P<p>[^"]+)"'
)
SRC_REF = re.compile(r"(?P<head>notchlingd/src/)(?P<name>[A-Za-z0-9_]+)(?P<tail>\.rs|/)")


def entry_stem(name):
    return name[:-3] if name.endswith(".rs") else name


def area_of(stem):
    if "_" not in stem:
        return None
    area, rest = stem.split("_", 1)
    if not area or not rest:
        return None
    return area


def area_counts(names):
    counts = {}
    for name in names:
        stem = entry_stem(name)
        if stem in KEEP_AT_ROOT:
            continue
        if "." in stem:
            continue
        area = area_of(stem)
        if area:
            counts.setdefault(area, []).append(name)
    return counts


def chosen_areas(names, min_files=MIN_FILES):
    return sorted(a for a, members in area_counts(names).items() if len(members) >= min_files)


def moves_for(names, area):
    out = []
    for name in sorted(names):
        stem = entry_stem(name)
        if stem in KEEP_AT_ROOT or area_of(stem) != area:
            continue
        if "." in stem:
            continue
        rest = stem.split("_", 1)[1]
        if name.endswith(".rs"):
            out.append((name, f"{area}/{rest}.rs"))
        elif "." not in name:
            out.append((name, f"{area}/{rest}"))
    return out


def check_moves(names, area, moves):
    problems = []
    news = [new for _, new in moves]
    if len(set(news)) != len(news):
        problems.append(f"{area}: two entries map to one path")
    if f"{area}/{LIST_FILE}.rs" in news or f"{area}/{LIST_FILE}" in news:
        problems.append(f"{area}: an entry would take the name {LIST_FILE}.rs of the list file")
    if area in names:
        problems.append(f"{area}: a folder of that name already exists")
    return problems


def parse_decls(text):
    out = []
    for m in MOD_DECL.finditer(text):
        out.append(
            {
                "start": m.start(),
                "end": m.end(),
                "attrs": [a.strip() for a in m.group("attrs").splitlines() if a.strip()],
                "vis": (m.group("vis") or "").strip(),
                "name": m.group("name"),
            }
        )
    return out


def list_vis(vis):
    return vis or "pub(crate)"


def fold_lib(text, area, rests, folder_rests=()):
    prefix = area + "_"
    decls = [d for d in parse_decls(text) if d["name"].startswith(prefix) and d["name"][len(prefix):] in rests]
    if not decls:
        return text, ""
    rows = []
    for d in decls:
        rest = d["name"][len(prefix):]
        target = f"{rest}/mod.rs" if rest in folder_rests else f"{rest}.rs"
        lines = list(d["attrs"]) + [f'#[path = "{target}"]', f"{list_vis(d['vis'])} mod {d['name']};"]
        rows.append("\n".join(lines))
    listing = "\n".join(rows) + "\n"
    export = "pub use" if any(d["vis"] == "pub" and not d["attrs"] for d in decls) else "use"
    block = f'#[path = "{area}/{LIST_FILE}.rs"]\nmod {area}_{LIST_FILE};\n{export} {area}_{LIST_FILE}::*;\n'
    out = []
    last = 0
    placed = False
    for d in decls:
        out.append(text[last:d["start"]])
        if not placed:
            out.append(block)
            placed = True
        last = d["end"]
    out.append(text[last:])
    return "".join(out), listing


def new_location(old_rel, moves):
    for old, new in moves:
        if old_rel == old:
            return new
        if old_rel.startswith(old + "/"):
            return new + old_rel[len(old):]
    return old_rel


def rewrite_literals(text, old_dir, new_dir, moves):
    def swap(m):
        literal = m.group("p")
        if literal.startswith("/"):
            return m.group(0)
        old_abs = posixpath.normpath(posixpath.join(old_dir, literal))
        new_abs = old_abs
        if old_abs == SRC or old_abs.startswith(SRC + "/"):
            inner = old_abs[len(SRC) + 1:]
            new_abs = f"{SRC}/{new_location(inner, moves)}" if inner else old_abs
        new_literal = posixpath.relpath(new_abs, new_dir)
        if new_literal == literal:
            return m.group(0)
        return f'{m.group("head")}"{new_literal}"'

    return PATH_LITERAL.sub(swap, text)


def move_table(moves):
    files = {old: new for old, new in moves if old.endswith(".rs")}
    dirs = {old: new for old, new in moves if not old.endswith(".rs")}
    return files, dirs


def rewrite_refs(text, moves):
    files, dirs = move_table(moves)

    def swap(m):
        name = m.group("name")
        tail = m.group("tail")
        if tail == ".rs":
            new = files.get(name + ".rs")
        else:
            new = dirs.get(name)
            if new is not None:
                new = new + "/"
        if new is None:
            return m.group(0)
        return m.group("head") + new

    return SRC_REF.sub(swap, text)


def rewrite_baseline(text, moves):
    data = json.loads(text)
    entries = []
    for e in data["entries"]:
        parts = e.split("|", 2)
        if len(parts) == 3:
            parts[1] = rewrite_refs(parts[1], moves)
        entries.append("|".join(parts))
    data["entries"] = sorted(entries)
    return json.dumps(data, indent=1, ensure_ascii=False) + "\n"


def git(repo, *args):
    subprocess.run(["git", "-C", str(repo), *args], check=True)


def all_rs(src):
    out = []
    for root, _, files in os.walk(src):
        for f in files:
            if f.endswith(".rs"):
                out.append(Path(root, f).relative_to(src).as_posix())
    return sorted(out)


def apply_area(repo, area, commit):
    repo = Path(repo)
    src = repo / SRC
    names = sorted(p.name for p in src.iterdir())
    moves = moves_for(names, area)
    problems = check_moves(names, area, moves)
    if problems:
        raise SystemExit("\n".join(problems))
    if not moves:
        return False
    for rel in all_rs(src):
        path = src / rel
        text = path.read_text(encoding="utf-8")
        new_rel = new_location(rel, moves)
        fixed = rewrite_literals(text, posixpath.dirname(f"{SRC}/{rel}"), posixpath.dirname(f"{SRC}/{new_rel}"), moves)
        if fixed != text:
            path.write_text(fixed, encoding="utf-8")
    (src / area).mkdir(exist_ok=True)
    for old, new in moves:
        git(repo, "mv", f"{SRC}/{old}", f"{SRC}/{new}")
    rests = {new.split("/", 1)[1][:-3] for _, new in moves if new.endswith(".rs")}
    folder_rests = {
        new.split("/", 1)[1]
        for _, new in moves
        if not new.endswith(".rs") and (src / new / "mod.rs").is_file()
    }
    rests |= folder_rests
    lib = src / "lib.rs"
    folded, listing = fold_lib(lib.read_text(encoding="utf-8"), area, rests, folder_rests)
    lib.write_text(folded, encoding="utf-8")
    (src / area / f"{LIST_FILE}.rs").write_text(listing, encoding="utf-8")
    git(repo, "add", f"{SRC}/{area}/{LIST_FILE}.rs", f"{SRC}/lib.rs")
    base = repo / BASELINE
    if base.is_file():
        base.write_text(rewrite_baseline(base.read_text(encoding="utf-8"), moves), encoding="utf-8")
    for rel in JSON_LISTS + DOC_FILES:
        p = repo / rel
        if p.is_file():
            old = p.read_text(encoding="utf-8")
            new = rewrite_refs(old, moves)
            if new != old:
                p.write_text(new, encoding="utf-8")
    touched = [f for f in (BASELINE,) + JSON_LISTS + DOC_FILES if (repo / f).is_file()]
    git(repo, "add", "-A", "--", SRC, *touched)
    if commit:
        git(repo, "commit", "-q", "-m", f"Fold crates/notchlingd/src {area}_* into {area}/ (Part of #527)")
    return True


def main(argv=None):
    ap = argparse.ArgumentParser(description="Plan or apply the move of notchlingd's flat <area>_*.rs files into one folder per area.")
    ap.add_argument("command", choices=("plan", "apply"))
    ap.add_argument("areas", nargs="*")
    ap.add_argument("--repo", default=".")
    ap.add_argument("--commit", action="store_true")
    args = ap.parse_args(argv)
    src = Path(args.repo) / SRC
    names = sorted(p.name for p in src.iterdir())
    areas = args.areas or chosen_areas(names)
    if args.command == "plan":
        for area in areas:
            moves = moves_for(names, area)
            print(f"{area}: {len(moves)} entries")
            for old, new in moves:
                print(f"  git mv {SRC}/{old} {SRC}/{new}")
        return 0
    for area in areas:
        if apply_area(args.repo, area, args.commit):
            print(f"folded {area}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
