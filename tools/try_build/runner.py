import argparse
import concurrent.futures
import importlib.util
import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time

import api
import procs
import world

HERE = os.path.dirname(os.path.abspath(__file__))
CASES = os.path.join(HERE, "cases")
NEEDED = ("NAME", "ISSUE", "SEES", "CHECKS", "STAND_INS")
AT_ONCE = 4
SECONDS = 100
BASE = "NOTCHLING_TRY_TEMP"
OK, FAILED, SKIPPED = "ok", "FAILED", "skipped"


class Refusal(Exception):
    pass


class Case:
    def __init__(self, module):
        missing = [name for name in (*NEEDED, "run") if not hasattr(module, name)]
        if missing:
            raise Refusal("%s has no %s" % (os.path.basename(module.__file__), ", ".join(missing)))
        self.name = module.NAME
        self.issue = module.ISSUE
        self.sees = module.SEES
        self.checks = module.CHECKS
        self.stand_ins = list(module.STAND_INS)
        self.seconds = getattr(module, "SECONDS", SECONDS)
        self.run = module.run

    def about(self):
        return {
            "name": self.name,
            "issue": self.issue,
            "sees": self.sees,
            "checks": self.checks,
            "standIns": self.stand_ins,
        }


def load(folder=CASES):
    cases = []
    for name in sorted(os.listdir(folder)):
        if not name.endswith(".py") or name.startswith("_"):
            continue
        spec = importlib.util.spec_from_file_location("try_case_" + name[:-3], os.path.join(folder, name))
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        cases.append(Case(module))
    names = [case.name for case in cases]
    twice = sorted({name for name in names if names.count(name) > 1})
    if twice:
        raise Refusal("two cases have the name %s" % ", ".join(twice))
    return cases


def pick(cases, wanted):
    unknown = [name for name in wanted if name not in [case.name for case in cases]]
    if unknown:
        raise Refusal("no case is called %s; --list shows them" % ", ".join(unknown))
    return [case for case in cases if not wanted or case.name in wanted]


def installed(path):
    places = ("/Applications", os.path.join(world.real_home(), "Applications"))
    return any(world.inside(path, place) for place in places if os.path.isdir(place))


def program_in(folder):
    program = os.path.join(os.path.abspath(folder), "notchling")
    if installed(program):
        raise Refusal("%s is the installed app; give the folder of a build that is not installed" % folder)
    if not (os.path.isfile(program) and os.access(program, os.X_OK)):
        raise Refusal("%s holds no notchling program" % folder)
    return program


def debug_build(root):
    build = ["cargo", "build", "--locked", "-j", "4", "-p", "notchling-notchlingd", "--bin", "notchling"]
    if subprocess.run(build, cwd=root, stdin=subprocess.DEVNULL, stdout=sys.stderr).returncode:
        raise Refusal("the debug build failed")
    asked = ["cargo", "metadata", "--format-version", "1", "--no-deps", "--locked"]
    found = subprocess.run(asked, cwd=root, stdin=subprocess.DEVNULL, capture_output=True, check=True)
    return program_in(os.path.join(json.loads(found.stdout)["target_directory"], "debug"))


def run_folder(base=None):
    base = base or os.environ.get(BASE) or "/tmp"
    if not os.path.isabs(base) or not os.path.isdir(base):
        raise Refusal("%s is no folder for temporary files" % base)
    try:
        world.refuse_real(base)
    except world.Failed as error:
        raise Refusal(str(error))
    return os.path.realpath(tempfile.mkdtemp(prefix="nltry-", dir=base))


def own_copy(program, folder):
    copy = os.path.join(folder, "target", "debug", "notchling")
    os.makedirs(os.path.dirname(copy))
    with open(os.path.join(folder, "target", "CACHEDIR.TAG"), "w"):
        pass
    shutil.copy2(program, copy)
    return copy


def one_line(text, size=400):
    return " ".join(str(text).split())[:size]


class Run:
    def __init__(self, folder, program, say=print, make=world.World):
        self.folder = folder
        self.program = program
        self.say = say
        self.make = make
        self.cancel = threading.Event()
        self.lock = threading.Lock()
        self.worlds = {}

    def try_case(self, number, case):
        started = time.time()
        at, state, why = None, OK, ""
        try:
            if self.cancel.is_set():
                raise world.Stopped("stopped before it began")
            folder = os.path.join(self.folder, "%02d" % number)
            os.mkdir(folder)
            at = self.make(folder, self.program, case.seconds, self.cancel)
            with self.lock:
                self.worlds[number] = at
            case.run(at)
        except world.Skipped as error:
            state, why = SKIPPED, one_line(error)
        except world.Stopped as error:
            state, why = SKIPPED, one_line(error)
        except (world.Failed, api.Refused, api.Gone) as error:
            state, why = FAILED, one_line(error)
        except Exception as error:
            state, why = FAILED, one_line("the case itself broke: %s: %s" % (type(error).__name__, error))
        seconds = time.time() - started
        left = self.end(number, at)
        if left and state == OK:
            state, why = FAILED, "programs still run after the case: %s" % left
        row = {"name": case.name, "issue": case.issue, "state": state, "why": why}
        row.update(seconds=round(seconds, 1), standIns=case.stand_ins)
        self.say(line_of(row))
        return row

    def end(self, number, at):
        if at is None:
            return []
        try:
            left = at.close()
        except Exception as error:
            left = [one_line(error)]
        with self.lock:
            self.worlds.pop(number, None)
        if not left:
            shutil.rmtree(at.root, ignore_errors=True)
        return left

    def watch(self, done):
        while not done.wait(2):
            with self.lock:
                active = list(self.worlds.values())
            for at in active:
                try:
                    at.keeper.look()
                except (OSError, subprocess.SubprocessError):
                    pass

    def all(self, cases):
        done = threading.Event()
        threading.Thread(target=self.watch, args=(done,), daemon=True).start()
        pool = concurrent.futures.ThreadPoolExecutor(AT_ONCE)
        order = sorted(enumerate(cases, 1), key=lambda pair: -pair[1].seconds)
        try:
            waiting = {number: pool.submit(self.try_case, number, case) for number, case in order}
            return [self.result(waiting[number]) for number in sorted(waiting)]
        finally:
            self.cancel.set()
            pool.shutdown(wait=True)
            done.set()

    def result(self, future):
        while True:
            try:
                return future.result(timeout=0.5)
            except concurrent.futures.TimeoutError:
                pass

    def sweep(self):
        left = procs.Keeper(self.folder).stop()
        shutil.rmtree(self.folder, ignore_errors=True)
        return left


def with_stand_ins(names):
    return ", stand-in for " + " and ".join(names) if names else ""


def line_of(row):
    head = "%-8s %-28s %5.1f s  %s%s" % (row["state"], row["name"], row["seconds"], row["issue"], with_stand_ins(row["standIns"]))
    return "%s  %s" % (head, row["why"]) if row["why"] else head


def counts(rows):
    return {state: sum(1 for row in rows if row["state"] == state) for state in (OK, FAILED, SKIPPED)}


def last_line(rows, seconds):
    n = counts(rows)
    return "%d ok, %d failed, %d skipped (a skipped case was not tried) in %.0f s" % (n[OK], n[FAILED], n[SKIPPED], seconds)


def exit_code(rows):
    n = counts(rows)
    return 0 if n[OK] and not n[FAILED] else 1


def interrupted(number, frame):
    raise KeyboardInterrupt


def listing(cases, as_json):
    if as_json:
        return json.dumps({"cases": [case.about() for case in cases]})
    lines = []
    for case in cases:
        lines.append("%s (%s%s)" % (case.name, case.issue, with_stand_ins(case.stand_ins)))
        lines.append("    a user sees: %s" % case.sees)
        lines.append("    it checks:   %s" % case.checks)
    return "\n".join(lines)


def main(argv=None, root=None):
    ap = argparse.ArgumentParser(
        prog="tools/try-build.sh",
        description="tries a build of Notchling in a home of its own, with a fake model, before it is installed",
        allow_abbrev=False,
    )
    ap.add_argument("--build", help="the folder with the notchling program; without it a debug build is made")
    ap.add_argument("--case", action="append", default=[], help="only this case; can be given more than once")
    ap.add_argument("--list", action="store_true", help="the cases, and what each one checks")
    ap.add_argument("--json", action="store_true", help="one JSON object at the end instead of lines")
    ns = ap.parse_args(argv)
    try:
        cases = pick(load(), ns.case)
        if ns.list:
            print(listing(cases, ns.json))
            return 0
        for number in (signal.SIGTERM, signal.SIGHUP):
            signal.signal(number, interrupted)
        folder = run_folder()
        try:
            program = program_in(ns.build) if ns.build else debug_build(root or os.path.dirname(os.path.dirname(HERE)))
            copy = own_copy(program, folder)
        except BaseException:
            shutil.rmtree(folder, ignore_errors=True)
            raise
        return finish(cases, folder, copy, ns.json)
    except Refusal as error:
        print("try-build: %s" % error, file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        print("try-build: stopped", file=sys.stderr)
        return 130


def finish(cases, folder, program, as_json):
    say = (lambda line: print(line, file=sys.stderr, flush=True)) if as_json else (lambda line: print(line, flush=True))
    run = Run(folder, program, say)
    started = time.time()
    try:
        rows = run.all(cases)
    finally:
        left = run.sweep()
        if left:
            print("try-build: these programs did not stop: %s" % left, file=sys.stderr)
    seconds = time.time() - started
    if as_json:
        print(json.dumps(dict(counts(rows), seconds=round(seconds, 1), cases=rows)))
    else:
        print(last_line(rows, seconds))
    return exit_code(rows)
