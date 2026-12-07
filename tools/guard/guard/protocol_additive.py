from __future__ import annotations

import json
import subprocess
from pathlib import Path
from typing import Any, List, Optional

RULE = "GUARD-PROTOCOL-ADDITIVE"
SCHEMA = Path("protocol/agentconsole.v1.schema.json")
SNAPSHOT = Path("protocol/agentconsole.v1.contract.json")
BASE_REFS = ("origin/main", "main")
IGNORED = frozenset({"description", "title", "$comment", "examples", "version", "$schema", "$id"})
VARIANTS = frozenset({"oneOf", "anyOf", "allOf"})


def contract(schema: Any) -> Any:
    if isinstance(schema, dict):
        return {k: contract(v) for k, v in schema.items() if k not in IGNORED}
    if isinstance(schema, list):
        return [contract(v) for v in schema]
    return schema


def _show(value: Any) -> str:
    text = json.dumps(value, ensure_ascii=False, sort_keys=True)
    return text if len(text) <= 80 else text[:77] + "..."


def _scalar(value: Any) -> bool:
    return not isinstance(value, (dict, list))


def _variant_problems(old: Any, candidates: List[Any], where: str) -> List[str]:
    best: Optional[List[str]] = None
    for new in candidates:
        found = compare(old, new, where)
        if not found:
            return []
        if best is None or len(found) < len(best):
            best = found
    return best or [f"{where} was removed"]


def _list_problems(old: List[Any], new: Any, where: str) -> List[str]:
    if not isinstance(new, list):
        return [f"{where} changed from a list to {_show(new)}"]
    out: List[str] = []
    for i, item in enumerate(old):
        if _scalar(item):
            if item not in new:
                out.append(f"{where} lost {_show(item)}")
        else:
            out += _variant_problems(item, new, f"{where}[{i}]")
    return out


def compare(old: Any, new: Any, where: str = "") -> List[str]:
    if isinstance(old, dict):
        if not isinstance(new, dict):
            return [f"{where or '/'} changed from an object to {_show(new)}"]
        out: List[str] = []
        for key, value in old.items():
            if key in IGNORED:
                continue
            path = f"{where}/{key}"
            if key not in new:
                out.append(f"{path} was removed or renamed")
            elif key == "required" and isinstance(value, list) and isinstance(new[key], list):
                for name in new[key]:
                    if name not in value:
                        out.append(f"{where}/required: {name} became required")
            elif key in VARIANTS and isinstance(value, list):
                out += _list_problems(value, new[key], path)
            else:
                out += compare(value, new[key], path)
        if "required" not in old and isinstance(new.get("required"), list) and new["required"]:
            out += [f"{where}/required: {name} became required" for name in new["required"]]
        return out
    if isinstance(old, list):
        return _list_problems(old, new, where)
    if old != new:
        return [f"{where} changed from {_show(old)} to {_show(new)}"]
    return []


def problems_between(old_schema: Any, new_schema: Any, against: str) -> List[str]:
    return [f"{RULE}: {p} (against {against}); the protocol only grows: add an optional field or op, "
            f"never rename, remove or retype one" for p in compare(contract(old_schema), contract(new_schema))]


def _read(path: Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def _git(repo: Path, *args: str) -> Optional[str]:
    try:
        out = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.SubprocessError):
        return None
    return out.stdout if out.returncode == 0 else None


def merge_base_schema(repo: Path) -> Optional[tuple]:
    for ref in BASE_REFS:
        base = _git(repo, "merge-base", "HEAD", ref)
        if not base or not base.strip():
            continue
        text = _git(repo, "show", f"{base.strip()}:{SCHEMA.as_posix()}")
        if text is None:
            continue
        try:
            return json.loads(text), f"{ref} ({base.strip()[:8]})"
        except ValueError:
            return None
    return None


def check(repo: Path, use_git: bool = True) -> List[str]:
    repo = Path(repo)
    schema_file = repo / SCHEMA
    if not schema_file.exists():
        return []
    try:
        current = _read(schema_file)
    except (OSError, ValueError) as e:
        return [f"{RULE}: {SCHEMA} cannot be read: {e}"]
    out: List[str] = []
    snapshot_file = repo / SNAPSHOT
    if snapshot_file.exists():
        try:
            out += problems_between(_read(snapshot_file), current, str(SNAPSHOT))
        except (OSError, ValueError) as e:
            out.append(f"{RULE}: {SNAPSHOT} cannot be read: {e}")
    else:
        out.append(f"{RULE}: {SNAPSHOT} is missing; run python3 -m guard protocol --update")
    if use_git:
        base = merge_base_schema(repo)
        if base is not None:
            seen = set(out)
            out += [p for p in problems_between(base[0], current, base[1]) if p not in seen]
    return out


def update(repo: Path) -> List[str]:
    repo = Path(repo)
    problems = check(repo)
    problems = [p for p in problems if "is missing" not in p]
    if problems:
        return problems
    (repo / SNAPSHOT).write_text(
        json.dumps(contract(_read(repo / SCHEMA)), indent=1, ensure_ascii=False) + "\n", encoding="utf-8")
    return []


def main(repo: Path, write: bool = False) -> int:
    problems = update(repo) if write else check(repo)
    if problems:
        print("\n".join(problems))
        return 1
    print(f"wrote {SNAPSHOT}" if write else "protocol additive: nothing removed, renamed or retyped")
    return 0
