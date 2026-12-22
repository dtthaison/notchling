from __future__ import annotations

import json
import math
import re
from pathlib import Path
from typing import Dict, List, Optional, Tuple

RULE = "GUARD-PERF-BUDGETS"
FILE = "perf-budgets.toml"
NAMES = (
    "cold_start_ms",
    "app_memory_start_mb",
    "app_memory_day_mb",
    "idle_cpu_chat_percent",
    "daemon_memory_mb",
    "chat_scroll_frame_minstructions",
    "app_binary_mb",
    "daemon_binary_mb",
)
TABLE = "budgets"
HEADER = re.compile(r"^\[([A-Za-z_][A-Za-z0-9_-]*)\]\s*(?:#.*)?$")
PAIR = re.compile(r"^([A-Za-z_][A-Za-z0-9_-]*)\s*=\s*([0-9][0-9_]*(?:\.[0-9]+)?)\s*(?:#.*)?$")

Budgets = Dict[str, float]


def parse(text: str) -> Tuple[Budgets, List[str]]:
    budgets: Budgets = {}
    problems: List[str] = []
    table: Optional[str] = None
    for n, raw in enumerate(text.splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        head = HEADER.match(line)
        if head:
            table = head.group(1)
            if table != TABLE:
                problems.append(f"{RULE}: {FILE}:{n} has the table [{table}]; the only table is [{TABLE}]")
            continue
        pair = PAIR.match(line)
        if not pair:
            problems.append(f"{RULE}: {FILE}:{n} is neither [{TABLE}] nor a name = number line")
            continue
        if table != TABLE:
            problems.append(f"{RULE}: {FILE}:{n} is outside the [{TABLE}] table")
            continue
        name = pair.group(1)
        if name not in NAMES:
            problems.append(f"{RULE}: {FILE}:{n} has the budget {name}, one of {', '.join(NAMES)}")
            continue
        if name in budgets:
            problems.append(f"{RULE}: {FILE}:{n} gives {name} a second value")
            continue
        value = float(pair.group(2).replace("_", ""))
        if value <= 0:
            problems.append(f"{RULE}: {FILE}:{n} has a {name} that is not above zero")
            continue
        budgets[name] = value
    for name in NAMES:
        if name not in budgets:
            problems.append(f"{RULE}: {FILE} has no budget for {name}")
    return budgets, problems


def over(budgets: Budgets, results: object) -> List[str]:
    if not isinstance(results, dict):
        return [f"{RULE}: the results are not a JSON object of budget name to measured value"]
    problems: List[str] = []
    for name, value in results.items():
        if name not in budgets:
            problems.append(f"{RULE}: the results have {name}, which is not a budget")
            continue
        if isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value) or value < 0:
            problems.append(f"{RULE}: the result for {name} is not a number from zero up")
            continue
        if value > budgets[name]:
            problems.append(f"{RULE}: {name} is {value:g}, over its budget of {budgets[name]:g}")
    return problems


def check(repo: Path, results: Optional[Path] = None) -> List[str]:
    path = Path(repo) / FILE
    if not path.is_file():
        return [f"{RULE}: {FILE} is missing"]
    budgets, problems = parse(path.read_text(encoding="utf-8"))
    if results is None:
        return problems
    try:
        measured = json.loads(Path(results).read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        return problems + [f"{RULE}: the results file can't be read as JSON: {e}"]
    return problems + over(budgets, measured)


def main(repo: Path, results: Optional[Path] = None) -> int:
    problems = check(repo, results)
    if problems:
        print("\n".join(problems))
        return 1
    print("perf budgets are well formed" + (" and the results are within them" if results else ""))
    return 0
