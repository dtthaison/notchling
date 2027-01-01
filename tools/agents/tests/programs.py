from __future__ import annotations

import json
import subprocess
from pathlib import Path

import check_here as here
import check_runner as runner


def head_of(cwd):
    return subprocess.run([here.own_git(), "-C", str(cwd), "rev-parse", "HEAD"], capture_output=True, text=True,
                          timeout=10, check=True).stdout.strip()


def crates_in(env):
    _, _, value = env.get(runner.TESTS, "").partition("=")
    return json.loads(value)[2:-1] if value else []


def program(name="unittests src/lib.rs", failed=(), crate=None, told=None, ended=True):
    lines = [f"     Running {name} (target/debug/deps/x-1)"]
    if crate:
        lines.append(runner.STARTED + crate)
    lines.extend(f"test {test} ... FAILED" for test in failed)
    if failed:
        lines.extend(["failures:", "failures:"])
    if ended:
        count = len(failed) if told is None else told
        lines.append(f"test result: {'FAILED' if count else 'ok'}. 3 passed; {count} failed; 0 ignored")
    if failed:
        lines.append("error: test failed, to rerun pass `--lib`")
    return lines


def told(failed, crates=()):
    groups = {}
    for target, name in failed:
        if target != "-":
            groups.setdefault(target, []).append(name)
    lines = []
    for target, names in groups.items():
        words = target.split()
        crate = words[1] if crates and words[0] == "-p" else None
        lines.extend(program(failed=names, crate=crate))
    for crate in crates or (() if failed else (None,)):
        lines.extend(program(crate=crate))
    return "".join(f"{line}\n" for line in lines)


class Asked:
    def __init__(self, failed=(), on_base=(), passes=None, flips=(), programs=None):
        self.failed, self.on_base, self.flips, self.programs = failed, on_base, flips, programs
        self.passes = passes or {}
        self.head = None
        self.tries = {}
        self.runs = []

    def note(self, cwd, env):
        self.head = head_of(cwd)
        Path(env["NOTCHLING_CHECK_FAILED"]).write_text("".join(f"{t}\t{n}\n" for t, n in self.failed))
        text = told(self.failed, crates_in(env)) if self.programs is None else self.programs
        if runner.PROGRAMS in env and env.get(runner.TESTS) != "0":
            Path(env[runner.PROGRAMS]).write_text(text)

    def end(self, place, name):
        tried = self.tries[place, name] = self.tries.get((place, name), 0) + 1
        if place == "change":
            return tried < self.passes.get(name, tried + 1)
        return name in self.on_base and not (name in self.flips and tried > 1)

    def run(self, argv, cwd):
        names = argv[argv.index("--exact") + 1:]
        place = "change" if head_of(cwd) == self.head else "base"
        self.runs.append((place, names))
        ends = [(name, self.end(place, name)) for name in names]
        lines = "".join(f"test {name} ... {'FAILED' if fails else 'ok'}\n" for name, fails in ends)
        return runner.Process(101 if any(fails for _, fails in ends) else 0, lines.encode())
