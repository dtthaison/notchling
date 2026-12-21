from __future__ import annotations

import re
from pathlib import Path
from typing import Dict, Iterable, Set, Tuple

FN_RE = re.compile(r"        pub fn (\w+)\(([^)]*)\) -> ([^{]+?) \{\n\s+(.*?)\n        \}")
CONST_RE = re.compile(r"pub const (\w+): Text = Text\(\d+, (\d+)\);")
KEYS_RE = re.compile(r"keys: &\[\n(.*?)\n    \],", re.S)
MOD_RE = re.compile(r"^    pub mod (\w+) \{", re.M)


def messages(rust_files: Dict[str, str]) -> Dict[str, Dict[str, Tuple[str, str, str, str, str]]]:
    modules: Dict[str, Dict[str, Tuple[str, str, str, str, str]]] = {}
    for name, text in sorted(rust_files.items()):
        if name == "mod.rs":
            continue
        found = MOD_RE.search(text)
        if not found:
            continue
        keys_block = KEYS_RE.search(text)
        keys = re.findall(r'"([^"]+)"', keys_block.group(1)) if keys_block else []
        consts = {const: int(index) for const, index in CONST_RE.findall(text)}
        fns = {}
        for match in FN_RE.finditer(text):
            fn, params, ret, body = match.groups()
            body = body.strip()
            plain = re.match(r"(\w+)\.get\(\)$", body)
            if plain:
                fns[fn] = ("text", params, ret, keys[consts[plain.group(1)]], "")
                continue
            formatted = re.match(r"crate::format\(Text\(\d+, (\d+)\), (&\[.*\])\)$", body)
            if formatted:
                fns[fn] = ("say", params, ret, keys[int(formatted.group(1))], formatted.group(2))
                continue
            raise ValueError(f"{name}: {fn}: unknown generated body")
        modules.setdefault(found.group(1), {}).update(fns)
    return modules


def used(engine_src: Path) -> Set[Tuple[str, str]]:
    out: Set[Tuple[str, str]] = set()
    for path in sorted(engine_src.rglob("*.rs")):
        if path.relative_to(engine_src).parts[0] == "words":
            continue
        text = path.read_text(encoding="utf-8")
        out.update(re.findall(r"crate::words::(\w+)::(\w+)", text))
        for alias in re.findall(r"use crate::words as (\w+);", text):
            out.update(re.findall(rf"(?<!::)\b{alias}::(\w+)::(\w+)", text))
        for module, alias in re.findall(r"use crate::words::(\w+) as (\w+);", text):
            out.update((module, fn) for fn in re.findall(rf"(?<!::)\b{alias}::(\w+)", text))
    return out


def lines_for(module: str, names: Iterable[str], fns: Dict[str, Tuple[str, str, str, str, str]]) -> list:
    lines = [f"pub mod {module} {{", "    #[allow(unused_imports)]", "    use crate::words::{say, text, Arg, Num};"]
    for name in names:
        kind, params, ret, key, args = fns[name]
        lines.append("")
        lines.append(f"    pub fn {name}({params}) -> {ret} {{")
        if kind == "text":
            lines.append(f'        text("{key}")')
        else:
            lines.append(f'        say("{key}", {args})')
        lines.append("    }")
    lines.append("}")
    lines.append("")
    return lines


def render(rust_files: Dict[str, str], engine_src: Path) -> str:
    modules = messages(rust_files)
    wanted = used(engine_src)
    missing = sorted(f"{m}::{f}" for m, f in wanted if m in modules and f not in modules[m])
    if missing:
        raise ValueError("the engine uses words that locales/ lacks: " + ", ".join(missing))
    lines: list = []
    for module in sorted({m for m, _ in wanted if m in modules}):
        names = sorted(f for m, f in wanted if m == module)
        lines.extend(lines_for(module, names, modules[module]))
    return "\n".join(lines)
