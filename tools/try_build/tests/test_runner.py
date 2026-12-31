import json
import os
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
import types
import unittest
from unittest import mock

import api
import leftovers
import procs
import runner
import world
from .places import need_the_programs, short_folder

TOP = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

SLOW = """
import sys
sys.path.insert(0, %r)
import subprocess
import runner

DEAF = "import signal, time; signal.signal(signal.SIGTERM, signal.SIG_IGN); print(1, flush=True); time.sleep(60)"

def run(at):
    pipes = dict(stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    child = subprocess.Popen([sys.executable, "-c", DEAF], env=at.env(), start_new_session=True, **pipes)
    child.stdout.readline()
    at.keeper.add(child)
    print("started", at.root, flush=True)
    at.pause(50)

class Slow:
    name, issue, seconds, stand_ins, run = "slow", "#1", 60, [], staticmethod(run)

runner.load = lambda: [Slow]
sys.exit(runner.main(["--build", sys.argv[1]]))
"""


def case(name, run=lambda at: None, **more):
    fields = dict(NAME=name, ISSUE="#1", SEES="a", CHECKS="b", STAND_INS=(), run=run)
    fields.update(more)
    module = types.SimpleNamespace(**fields)
    module.__file__ = name + ".py"
    return runner.Case(module)


class FakeWorld:
    left = []

    def __init__(self, folder, program, seconds, cancel):
        self.root = folder
        self.cancel = cancel
        self.keeper = mock.Mock()

    def close(self):
        return self.left


def fails(error):
    def run(at):
        raise error

    return run


class Folder(unittest.TestCase):
    def setUp(self):
        self.folder = os.path.realpath(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.folder, True)

    def program(self, *parts):
        path = os.path.join(self.folder, *parts, "notchling")
        world.script(path, "#!/bin/sh\nexit 0\n")
        return os.path.dirname(path)


class Outcomes(Folder):
    def rows(self, *cases, make=FakeWorld):
        self.said = []
        run = runner.Run(self.folder, "program", self.said.append, make)
        return {row["name"]: row for row in run.all(list(cases))}

    def test_every_outcome_has_its_word_and_reason(self):
        rows = self.rows(
            case("fine"),
            case("wrong", fails(world.Failed("the list\nis empty"))),
            case("absent", fails(world.Skipped("no Claude Code"))),
            case("refused", fails(api.Refused("x.y", {"message": "no", "data": {}}))),
            case("broken", fails(KeyError("a"))),
        )
        states = [rows[name]["state"] for name in ("fine", "wrong", "absent", "refused", "broken")]
        self.assertEqual(states, ["ok", "FAILED", "skipped", "FAILED", "FAILED"])
        self.assertEqual(rows["wrong"]["why"], "the list is empty")
        self.assertIn("the case itself broke", rows["broken"]["why"])
        self.assertEqual(len(self.said), 5)
        self.assertEqual(os.listdir(self.folder), [])

    def test_a_skipped_case_never_counts_as_passed(self):
        ok, failed, skipped = [{"state": state, "name": state} for state in ("ok", "FAILED", "skipped")]
        codes = [([ok], 0, 0), ([ok, skipped], 3, 0), ([skipped], 3, 3), ([], 3, 3), ([ok, failed, skipped], 1, 1)]
        for rows, strict, allowed in codes:
            self.assertEqual((runner.exit_code(rows), runner.exit_code(rows, True)), (strict, allowed), rows)
        self.assertEqual(runner.last_line([ok, skipped], 3), "1 ok, 0 failed, 1 skipped in 3 s. 1 SKIPPED, NOT TRIED: skipped")
        self.assertEqual(runner.last_line([ok], 3), "1 ok, 0 failed, 0 skipped in 3 s")

    def test_at_most_four_run_at_once(self):
        lock, now, most = threading.Lock(), [0], [0]

        def run(at):
            with lock:
                now[0] += 1
                most[0] = max(most[0], now[0])
            time.sleep(0.02)
            with lock:
                now[0] -= 1

        self.rows(*[case("c%d" % n, run) for n in range(12)])
        self.assertLessEqual(most[0], 4)
        self.assertGreater(most[0], 1)

    def test_a_program_left_running_fails_the_case(self):
        class Leaves(FakeWorld):
            left = [77]

        rows = self.rows(case("fine"), make=Leaves)
        self.assertEqual(rows["fine"]["state"], "FAILED")
        self.assertIn("77", rows["fine"]["why"])

    def test_the_line_names_the_stand_in(self):
        rows = self.rows(case("fine", STAND_INS=("Codex",)))
        self.assertIn("stand-in for Codex", runner.line_of(rows["fine"]))


class Cases(unittest.TestCase):
    def test_every_case_is_complete_and_has_its_own_name(self):
        cases = runner.load()
        self.assertGreaterEqual(len(cases), 16)
        for found in cases:
            self.assertRegex(found.issue, r"^#\d+(, #\d+)*$")
            self.assertTrue(found.sees and found.checks)
            self.assertTrue(set(found.stand_ins) <= {"Codex", "Antigravity"})

    def test_a_case_without_a_field_is_refused(self):
        module = types.SimpleNamespace(NAME="x", run=print)
        module.__file__ = "x.py"
        with self.assertRaisesRegex(runner.Refusal, "ISSUE"):
            runner.Case(module)

    def test_an_unknown_name_is_refused(self):
        with self.assertRaises(runner.Refusal):
            runner.pick([case("one")], ["two"])
        self.assertEqual([c.name for c in runner.pick([case("one"), case("two")], ["two"])], ["two"])

    def test_the_list_says_what_each_case_checks(self):
        cases = runner.load()
        told = json.loads(runner.listing(cases, True))["cases"]
        self.assertEqual(set(told[0]), {"name", "issue", "sees", "checks", "standIns"})
        self.assertIn("a user sees", runner.listing(cases, False))


class Refusals(Folder):
    def test_a_temp_folder_in_the_real_home_is_refused(self):
        inner = os.path.join(self.folder, "inner")
        os.mkdir(inner)
        os.symlink(inner, os.path.join(self.folder, "link"))
        with mock.patch.object(world, "real_home", return_value=inner):
            for base in (inner, os.path.join(self.folder, "link"), self.folder, "/", "relative"):
                with self.assertRaises(runner.Refusal, msg=base):
                    runner.base_folder(base)
        self.assertEqual(os.listdir(inner), [])

    def test_the_installed_app_is_refused(self):
        app = self.program("Applications", "Notchling.app", "Contents", "MacOS")
        with mock.patch.object(world, "real_home", return_value=self.folder):
            with self.assertRaisesRegex(runner.Refusal, "installed app"):
                runner.program_in(app)
            with self.assertRaisesRegex(runner.Refusal, "no notchling program"):
                runner.program_in(self.folder)
            self.assertTrue(runner.program_in(self.program("build")).endswith("build/notchling"))


class CutOff(unittest.TestCase):
    def setUp(self):
        need_the_programs()
        self.base = short_folder()
        self.addCleanup(shutil.rmtree, self.base, True)
        world.script(os.path.join(self.base, "build", "notchling"), "#!/bin/sh\nexit 0\n")

    def start(self):
        args = [sys.executable, "-c", SLOW % TOP, os.path.join(self.base, "build")]
        env = dict(os.environ, NOTCHLING_TRY_TEMP=self.base)
        child = subprocess.Popen(args, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.addCleanup(child.communicate)
        self.addCleanup(child.kill)
        return child, child.stdout.readline().split()[1]

    def programs(self, root):
        return [row.command for row in procs.table().values() if procs.marked(root).search(row.command)]

    def test_ctrl_c_stops_every_program_and_removes_the_folder(self):
        for number in (signal.SIGINT, signal.SIGTERM):
            child, root = self.start()
            self.assertEqual(len(self.programs(root)), 1)
            for _ in range(8):
                child.send_signal(number)
                time.sleep(0.1)
            _, said = child.communicate(timeout=60)
            self.assertEqual(child.returncode, 130, said)
            self.assertEqual((os.listdir(self.base), self.programs(root)), (["build"], []))

    def test_the_next_run_clears_what_a_killed_one_left(self):
        child, root = self.start()
        self.assertEqual(leftovers.clear(self.base), {})
        child.kill()
        child.wait(60)
        self.assertEqual(len(self.programs(root)), 1)
        self.assertEqual(leftovers.clear(self.base), {os.path.dirname(root): []})
        self.assertEqual((os.listdir(self.base), self.programs(root)), (["build"], []))
