#!/usr/bin/env python3

from __future__ import annotations

import argparse
import json
import re
import shutil
import sys
from pathlib import Path
from typing import Dict, List, Optional, Tuple

import check
import emit_android
import emit_arb
import emit_rust
import emit_xcstrings
import gen_engine_words
import ftl
import report

ROOT = Path(__file__).resolve().parents[2]
RULE_GEN = "GUARD-LOCALE-GEN"
RULE_SUBSET = check.RULE_SUBSET
RULE_MATCH = check.RULE_MATCH
LOCALES = ROOT / "locales"
RUST_DIR = ROOT / "crates/locale/src/generated"
ARB_DIR = ROOT / "apps/flutter/lib/l10n"
ENGINE_SRC = [ROOT / f"crates/{name}/src" for name in ("core", "transcript", "engine")]
ENGINE_MIRROR = ROOT / "crates/core/src/words/mirror.rs"


def shown(path: Path) -> str:
    try:
        return path.resolve().relative_to(ROOT).as_posix()
    except ValueError:
        return str(path)


def validate(root: Path) -> Tuple[check.Tree, List[check.Problem]]:
    tree, problems = check.load(root)
    problems = list(problems)
    problems += check.check_structure(tree)
    problems += check.check_match(tree)
    return tree, problems


def expected(tree: check.Tree, rust_dir: Path, arb_dir: Path) -> Dict[Path, str]:
    out: Dict[Path, str] = {}
    outputs = tree.config.outputs
    if "rust" in outputs:
        out.update((rust_dir / name, text) for name, text in emit_rust.render(tree).items())
    if "arb" in outputs:
        for tag in tree.config.ship:
            if tag in tree.langs:
                out[arb_dir / emit_arb.file_name(tag)] = emit_arb.render(tree, tag)
    return out


def read_raw(path: Path) -> Dict[str, object]:
    return json.loads(path.read_text(encoding="utf-8"))


def write_raw(path: Path, raw: Dict[str, object]) -> None:
    body = ",\n".join(f'  "{key}": {json.dumps(value, ensure_ascii=False)}' for key, value in raw.items())
    path.write_text("{\n" + body + "\n}\n", encoding="utf-8")


def command_new(root: Path, tag: str) -> int:
    if not check.TAG_RE.match(tag):
        print(f"{RULE_SUBSET}: {tag}: not a language tag in the form de, pt-BR, zh-Hans", file=sys.stderr)
        return 1
    target = root / tag
    if target.exists():
        print(f"{RULE_SUBSET}: {shown(target)}: the folder exists already", file=sys.stderr)
        return 1
    cfg_path = root / "languages.json"
    raw = read_raw(cfg_path)
    if tag in raw.get("ship", []) or tag in raw.get("draft", []):
        print(f"{RULE_SUBSET}: {shown(cfg_path)}: {tag} is listed already", file=sys.stderr)
        return 1
    source = root / str(raw.get("source", "en"))
    shutil.copytree(source, target)
    shared = target / "shared.ftl"
    if shared.is_file():
        kept = [l for l in shared.read_text(encoding="utf-8").split("\n") if not l.startswith("-brand-")]
        shared.write_text(re.sub(r"\n{3,}", "\n\n", "\n".join(kept)), encoding="utf-8")
    raw["draft"] = list(raw.get("draft", [])) + [tag]
    write_raw(cfg_path, raw)
    print(f"created {shown(target)} and listed {tag} in draft; translate it, then run python3 tools/locale/gen.py")
    return 0


def prune_text(text: str, res: ftl.Resource, keys: set) -> Tuple[str, int]:
    lines = text.split("\n")
    drop = set()
    count = 0
    for msg in res.messages:
        if msg.key in keys:
            count += 1
            for no in range(msg.first, msg.last + 1):
                drop.add(no)
    kept = [line for no, line in enumerate(lines, 1) if no not in drop]
    joined = re.sub(r"\n{3,}", "\n\n", "\n".join(kept)).strip("\n")
    return (joined + "\n" if joined else ""), count


def command_prune(root: Path) -> int:
    tree, problems = check.load(root)
    if problems:
        for p in problems:
            print(p, file=sys.stderr)
        return 1
    en = check.english(tree)
    total = 0
    for tag, lang in sorted(tree.langs.items()):
        if tag == tree.config.source:
            continue
        for rel, res in sorted(lang.files.items()):
            stale = {m.key for m in res.messages if m.key not in en}
            if not stale:
                continue
            path = root / tag / rel
            new, count = prune_text(path.read_text(encoding="utf-8"), res, stale)
            if new:
                path.write_text(new, encoding="utf-8")
            else:
                path.unlink()
            total += count
            print(f"pruned {count} from {res.path}")
    print(f"pruned {total} messages")
    return 0


def command_report(tree: check.Tree, args: argparse.Namespace) -> int:
    if args.missing:
        tags = [args.lang] if args.lang else [t for t in check.listed(tree.config) if t != tree.config.source]
        for tag in tags:
            for key in report.missing(tree, tag):
                print(f"{tag}: {key}")
        return 0
    items = report.rows(tree, args.lang)
    sys.stdout.write(report.markdown(items) if args.markdown else report.text(items))
    return 0


def extra_outputs(tree: check.Tree, files: Dict[Path, str], rust_dir: Path, arb_dir: Path) -> List[Path]:
    candidates = []
    if "rust" in tree.config.outputs:
        candidates.extend(rust_dir.rglob("*.rs"))
        if rust_dir.resolve() == RUST_DIR.resolve():
            candidates.append(rust_dir.with_suffix(".rs"))
    if "arb" in tree.config.outputs:
        candidates.extend(arb_dir.glob("app_*.arb"))
    return sorted(path for path in candidates if path not in files and path.is_file())


def command_check(files: Dict[Path, str], extras: List[Path]) -> int:
    status = 0
    for path, text in sorted(files.items()):
        have = path.read_bytes() if path.is_file() else None
        if have != text.encode("utf-8"):
            print(f"{RULE_GEN}: {shown(path)}:1: out of date; run python3 tools/locale/gen.py", file=sys.stderr)
            status = 1
    for path in extras:
        print(f"{RULE_GEN}: {shown(path)}:1: unexpected output; run python3 tools/locale/gen.py", file=sys.stderr)
        status = 1
    return status


def command_write(files: Dict[Path, str], extras: List[Path]) -> None:
    for path, text in sorted(files.items()):
        content = text.encode("utf-8")
        if path.is_file() and path.read_bytes() == content:
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
        print(f"wrote {shown(path)}")
    for path in extras:
        path.unlink()
        print(f"removed {shown(path)}")


def command_native(tree: check.Tree, ios: Optional[str], android: Optional[str]) -> None:
    if ios:
        target = Path(ios)
        target.mkdir(parents=True, exist_ok=True)
        (target / "Localizable.xcstrings").write_text(emit_xcstrings.render(tree), encoding="utf-8")
        print(f"wrote {shown(target / 'Localizable.xcstrings')}")
    if android:
        target = Path(android)
        for rel, text in emit_android.render(tree).items():
            dest = target / rel
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_text(text, encoding="utf-8")
            print(f"wrote {shown(dest)}")


def engine_paths(args: argparse.Namespace, rust_dir: Path) -> Tuple[Optional[List[Path]], Optional[Path]]:
    if args.engine_src or args.engine_mirror:
        return ([Path(args.engine_src)] if args.engine_src else None, Path(args.engine_mirror) if args.engine_mirror else None)
    if rust_dir.resolve() == (ROOT / "crates/locale/src/generated").resolve():
        return ENGINE_SRC, ENGINE_MIRROR
    return None, None


def main(argv: Optional[List[str]] = None) -> int:
    parser = argparse.ArgumentParser(description="Check locales/ and write every platform's words.")
    parser.add_argument("--check", action="store_true", help="write nothing; exit 1 on a problem or a stale output")
    parser.add_argument("--report", action="store_true", help="print how complete each language is")
    parser.add_argument("--lang", help="with --report: one language")
    parser.add_argument("--missing", action="store_true", help="with --report: list the missing keys")
    parser.add_argument("--markdown", action="store_true", help="with --report: a markdown table")
    parser.add_argument("--new", metavar="TAG", help="copy en/ to TAG/ as a start and list it as a draft")
    parser.add_argument("--prune", action="store_true", help="remove keys English no longer has from every translation")
    parser.add_argument("--ios", metavar="DIR", help="write Localizable.xcstrings into DIR")
    parser.add_argument("--android", metavar="DIR", help="write values*/strings.xml into DIR")
    parser.add_argument("--locales", default=str(LOCALES), help="the locales folder")
    parser.add_argument("--rust", default=str(RUST_DIR), metavar="DIR", help="where the Rust modules go")
    parser.add_argument("--arb-dir", default=str(ARB_DIR), help="where the ARB files go")
    parser.add_argument("--engine-src", help="the engine sources whose words get a mirror (default with the default --rust)")
    parser.add_argument("--engine-mirror", help="where the engine's words mirror goes (default with the default --rust)")
    args = parser.parse_args(argv)

    root = Path(args.locales)
    rust_dir = Path(args.rust)
    arb_dir = Path(args.arb_dir)

    if args.new:
        return command_new(root, args.new)
    if args.prune:
        return command_prune(root)

    tree, problems = validate(root)
    if problems:
        for problem in problems:
            print(problem, file=sys.stderr)
        return 1

    if args.report:
        return command_report(tree, args)
    if args.ios or args.android:
        command_native(tree, args.ios, args.android)
        return 0

    try:
        files = expected(tree, rust_dir, arb_dir)
        engine_src, engine_mirror = engine_paths(args, rust_dir)
        if engine_src and engine_mirror and "rust" in tree.config.outputs:
            rust_files = {path.name: text for path, text in files.items() if path.parent == rust_dir}
            files[engine_mirror] = gen_engine_words.render(rust_files, engine_src)
    except ValueError as error:
        print(f"{RULE_GEN}: {error}", file=sys.stderr)
        return 1
    extras = extra_outputs(tree, files, rust_dir, arb_dir)
    if args.check:
        return command_check(files, extras)
    command_write(files, extras)
    sys.stdout.write(report.text(report.rows(tree)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
