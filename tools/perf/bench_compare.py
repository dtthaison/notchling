from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Dict, List, Optional

from guard import perf

PREFIX = "bench-json: "
LIMIT_PERCENT = 10.0
WORK = "minstructions_per_frame"
ROOM = {"root": 2.0, WORK: 1.5}
METRICS = ("root", WORK, "ms_per_frame")
SCROLL = "scroll"
IDLE = "idle"

Bench = Dict[str, Dict[str, float]]


def parse(log: str) -> Bench:
    out: Bench = {}
    for line in log.splitlines():
        line = line.strip()
        if not line.startswith(PREFIX):
            continue
        try:
            row = json.loads(line[len(PREFIX):])
        except ValueError:
            continue
        mode = row.get("mode")
        if not isinstance(mode, str):
            continue
        out[mode] = {m: float(row[m]) for m in METRICS if isinstance(row.get(m), (int, float))}
    return out


def regressions(current: Bench, baseline: Bench, percent: float = LIMIT_PERCENT) -> List[str]:
    problems: List[str] = []
    for mode, metrics in sorted(current.items()):
        before = baseline.get(mode, {})
        for name, value in sorted(metrics.items()):
            if name not in ROOM or name not in before or (name == "root" and mode != IDLE):
                continue
            allowed = before[name] * (1 + percent / 100.0) + ROOM[name]
            if value > allowed:
                problems.append(
                    f"{mode} {name} is {value:g}, over {percent:g}% worse than main's {before[name]:g}"
                )
    return problems


def budget_problems(current: Bench, budgets: perf.Budgets) -> List[str]:
    if SCROLL not in current:
        return []
    scroll = current[SCROLL].get(WORK)
    if not scroll:
        return ["the scroll bench counted no CPU instructions"]
    return [p.replace(perf.RULE + ": ", "") for p in perf.over(budgets, {"chat_scroll_frame_minstructions": scroll})]


def main(argv: Optional[List[str]] = None) -> int:
    ap = argparse.ArgumentParser(description="bench-json lines of a render bench run, against main's last result and the budgets")
    ap.add_argument("--log", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--baseline")
    ap.add_argument("--budgets", default=perf.FILE)
    args = ap.parse_args(argv)
    current = parse(Path(args.log).read_text(encoding="utf-8", errors="replace"))
    if not current:
        print("no bench-json lines in the log", file=sys.stderr)
        return 1
    Path(args.out).write_text(json.dumps(current, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    for mode, metrics in sorted(current.items()):
        print(f"{mode}: " + ", ".join(f"{name} {value:g}" for name, value in metrics.items()))
    budgets, shape = perf.parse(Path(args.budgets).read_text(encoding="utf-8"))
    problems = list(shape) + budget_problems(current, budgets)
    base = Path(args.baseline) if args.baseline else None
    if base is not None and base.is_file():
        try:
            problems += regressions(current, json.loads(base.read_text(encoding="utf-8")))
        except ValueError:
            problems.append(f"the baseline {base} is not JSON")
    elif base is not None:
        print(f"no baseline at {base}: only the budgets are checked")
    if problems:
        print("\n".join(problems))
        return 1
    print("the render bench is within the budgets and main's last result")
    return 0


if __name__ == "__main__":
    sys.exit(main())
