from __future__ import annotations

import errno
import os
import shutil
import sys
import tempfile
import time
import unittest
from contextlib import suppress
from pathlib import Path
from unittest import mock

import check_here as here
import check_runner as runner

from .programs import program
from .test_check_again import ONE, Checked, lines
from .test_check_here import Here, Shell, unboxed
from .test_check_part_run import SCRIPT, Parted, Scoped, part_of
from .test_check_runner import Rig

PLAIN = {"PATH": "/bin:/usr/bin"}
NET = "Running tests/net.rs (target/debug/deps/x-1)"
LEAVES = """import subprocess, sys
print(subprocess.Popen([sys.executable, "-c", sys.argv[1]]).pid, flush=True)
sys.stdin.read()
"""
WAITS = "import time; time.sleep(60)"


class Leaving:
    def __init__(self, case, shell, folders):
        self.shell, self.folders, self.seen, self.shut = shell, folders, [], []
        case.addCleanup(self.open)

    def open(self):
        for folder in self.shut:
            with suppress(FileNotFoundError):
                folder.chmod(0o700)

    def __call__(self, argv, cwd, env, deadline):
        inner = unboxed(argv)
        if inner[0] == "/bin/sh":
            return runner.run_process(inner, cwd, {**env, **PLAIN}, deadline)
        done = self.shell(argv, cwd, env, deadline)
        if inner[0] == "/bin/bash" or "--exact" in inner:
            built, changed = Path(env["CARGO_TARGET_DIR"], "built"), Path(cwd) / "src.txt"
            places = [Path(cwd), *(Path(env[name]) for name in self.folders), Path(env["CARGO_TARGET_DIR"], "tmp")]
            found = [sorted(os.listdir(place)) if place.is_dir() else None for place in places]
            self.seen.append((found, changed.read_text() if changed.exists() else None, built.exists()))
            for place in places:
                (place / "left/deep").mkdir(parents=True)
                (place / "left/deep/file").write_text("left")
                self.shut.append(place / "left/deep")
                self.shut[-1].chmod(0)
                (place / ".hidden").symlink_to("nowhere")
            changed.write_text("written by a test\n")
            built.parent.mkdir(exist_ok=True)
            built.write_text("built")
        return done


class CleanTests(unittest.TestCase):
    def test_every_run_after_the_first_starts_clean_and_keeps_what_was_built(self):
        rig = Here(self).ready()
        shell = Shell(ONE, on_base=("x",))
        process = Leaving(self, shell, ("HOME", "TMPDIR"))
        content, _ = rig.here(process)
        self.assertEqual(content["steps"][0]["result"], "pass")
        self.assertEqual([place for place, _ in shell.runs], ["change", "change", "base", "base"])
        change, base = [".git", "Cargo.lock", "src.txt", "tools"], [".git", "Cargo.lock", "tools"]
        self.assertEqual(process.seen[1:], [
            ([change, [], [], []], "change\n", True), ([change, [], [], []], "change\n", True),
            ([base, [], [], []], None, False), ([base, [], [], []], None, True)])

    def test_a_machine_gives_them_a_home_and_a_temp_folder_of_their_own(self):
        rig = Rig(self)
        rig.drop(manifest={"kinds": ["full"]})
        rig.warm_cache(rig.locks())
        (rig.home / "kept").write_text("the user's")
        shell = Shell(ONE, on_base=("x",))
        process = Leaving(self, shell, ())
        places = []

        def noted(argv, cwd, env, deadline):
            if "--exact" in argv:
                places.append((Path(env["HOME"]), Path(env["TMPDIR"])))
                self.assertEqual([os.listdir(folder) for folder in places[-1]], [[], []])
                for folder in places[-1]:
                    (folder / "left").write_text("left")
            return process(argv, cwd, env, deadline)

        result, _ = rig.run(process=noted)
        self.assertEqual(result["steps"][0]["result"], "pass")
        self.assertEqual([place for place, _ in shell.runs], ["change", "change", "base", "base"])
        self.assertEqual(len(set(places)), 1)
        self.assertNotIn(rig.home, places[0])
        self.assertEqual(os.listdir(rig.home), ["kept"])
        self.assertEqual([(built, found[1]) for found, _, built in process.seen[1:]], [(True, [])] * 4)

    def test_what_a_test_left_shut_can_be_removed_even_when_the_test_fails(self):
        case, folder = unittest.TestCase(), Path(tempfile.mkdtemp(prefix="check-left-"))
        self.addCleanup(shutil.rmtree, folder, True)
        process = Leaving(case, lambda *_: runner.Process(0, b""), ())
        (folder / "repo").mkdir()
        process(["/bin/bash"], folder / "repo", {"CARGO_TARGET_DIR": str(folder / "target")}, 0)
        case.doCleanups()
        self.assertEqual(len(process.shut), 2)
        shutil.rmtree(folder)

    def test_a_link_in_the_place_of_a_folder_goes_and_a_missing_one_is_made(self):
        tree = Path(tempfile.mkdtemp(prefix="check-empty-"))
        self.addCleanup(shutil.rmtree, tree, True)
        for name in ("repo", "home", "away"):
            (tree / name).mkdir()
            (tree / name / "kept").write_text("x")
        (tree / "tmp").symlink_to(tree / "away")
        (tree / "file").write_text("x")
        folders = [str(tree / name) for name in ("home", "tmp", "file", "target/tmp")]
        done = runner.run_process(["/bin/sh", "-c", runner.EMPTIES, "sh", str(tree / "repo"), *folders], None, PLAIN,
                                  time.monotonic() + 20)
        self.assertEqual(done.code, 0, done.output)
        for folder in map(Path, folders):
            self.assertEqual((folder.is_symlink(), os.listdir(folder)), (False, []), folder)
        self.assertEqual([os.listdir(tree / name) for name in ("repo", "away")], [["kept"], ["kept"]])

    def test_a_folder_that_cant_be_emptied_passes_no_test(self):
        rig = Here(self).ready()
        shell = Shell(ONE, on_base=("x",), passes={"x": 1})

        def process(argv, cwd, env, deadline):
            return runner.Process(1, b"stays") if unboxed(argv)[0] == "/bin/sh" else shell(argv, cwd, env, deadline)

        content, _ = rig.here(process)
        self.assertEqual((content["steps"][0]["result"], shell.runs), ("fail", []))


class RescuedTests(Checked):
    def checked(self, programs=None, failed=ONE, script=SCRIPT):
        rig = Parted(self, script=script, scope=None)
        shell = Shell(failed, on_base=("x",), code=0, programs=programs)
        step, log = self.check(shell, rig)
        return step, log, shell.runs

    def test_a_test_an_older_script_rescued_is_run_again_clean(self):
        step, log, runs = self.checked()
        self.assertEqual((step["result"], step["excused"]), ("pass", ["x"]), log)
        self.assertEqual([place for place, _ in runs], ["change", "change", "base", "base"])

    def test_a_good_end_never_hides_a_program_that_did_not_end_well(self):
        silent = program("tests/net.rs", crate="b", ended=False)
        for failed, first in ((ONE, program(failed=["x"])), ((), program())):
            for other in (silent, program("tests/net.rs", told=1), program("tests/net.rs", failed=["z"])):
                step, log, runs = self.checked(lines(first, other), failed)
                self.assertEqual((step["result"], step.get("again"), runs), ("fail", None, []), log)
                self.assertTrue(log.endswith(f"{runner.UNCLEAR}\n{NET}\n"), log)

    def test_a_good_end_with_nothing_to_count_passes(self):
        for programs, failed, script in ((lines(program()), (), SCRIPT), ("", ONE, "exit 0\n")):
            step, log, _ = self.checked(programs, failed, script)
            self.assertEqual(step["result"], "pass", log)


class BesideTests(Checked):
    def test_a_failed_test_is_run_again_and_compared_when_another_step_failed_too(self):
        failed = [*ONE, ("-p b --test all", "y"), ("-p b --test all", "z"), ("-", "test-python")]
        shell = Shell(failed, on_base=("x",), passes={"y": 1}, code=1,
                      programs=lines(program(failed=["x"]), program(failed=["y", "z"])))
        step, log = self.check(shell)
        self.assertEqual((step["result"], step.get("again"), step.get("excused")), ("fail", ["y"], None))
        self.assertTrue(log.endswith("run again:\ny\n\nAlso fails without this change:\nx\n"
                                     "\nFailed here and is not known to fail without this change:\nz\n"), log)

    def test_a_step_that_failed_alone_runs_nothing_again(self):
        shell = Shell([("-", "test-python")], code=1, programs=lines(program()))
        step, log = self.check(shell)
        self.assertEqual((step["result"], shell.runs, log), ("fail", [], "checks ran\n"))

    def test_a_list_that_names_another_step_never_passes_a_check(self):
        for code in (0, runner.ONLY_TESTS):
            shell = Shell([*ONE, ("-", "test-python")], on_base=("x",), code=code)
            step, _ = self.check(shell, Parted(self, scope=None))
            self.assertEqual((step["result"], shell.runs), ("fail", []))

    def test_what_stops_the_comparison_leaves_a_failed_check_failed(self):
        for error, name, result in ((runner.Deadline(), "full", "timeout"), (OSError(errno.ENOSPC, "x"), "disk_full", "fail"),
                                    (runner.Refused(runner.DISK_FULL), "disk_full", "fail")):
            for code in (runner.ANY_STEP, runner.ONLY_TESTS):
                rig, shell, beside = Here(self).ready(), Shell(ONE, code=code), code == runner.ANY_STEP

                def process(argv, cwd, env, deadline, shell=shell, error=error):
                    if "--exact" in argv:
                        raise error
                    return shell(argv, cwd, env, deadline)

                content, _ = rig.here(process)
                [step] = content["steps"]
                self.assertEqual((step["name"], step["result"]), ("full", "fail") if beside else (name, result))
                log = (rig.root / "job-1/out" / step["log"]).read_text()
                self.assertEqual(log.endswith(f"checks ran\n\n{runner.NOT_COMPARED}\nx\n"), beside, log)

    def test_only_a_comparison_that_can_still_pass_the_check_counts_its_time(self):
        for code, seconds in ((runner.ANY_STEP, 100), (runner.ONLY_TESTS, 140)):
            shell, clock = Shell(ONE, on_base=("x",), code=code), [1000.0]

            def process(argv, cwd, env, deadline, shell=shell, clock=clock):
                clock[0] += {"/bin/bash": 100, "cargo": 10}.get(unboxed(argv)[0], 0)
                return shell(argv, cwd, env, deadline)

            with mock.patch.object(runner.time, "monotonic", lambda clock=clock: clock[0]):
                step, _ = self.check(process)
            self.assertEqual((len(shell.runs), step["ms"]), (4, seconds * 1000))


class EndsTests(unittest.TestCase):
    def results(self, names, *outputs):
        ran = iter(outputs)
        check = mock.Mock(target_words=str.split)
        return runner.Check.results(check, lambda argv: runner.Process(*next(ran)), {"--lib": names})["--lib"]

    def test_a_test_that_names_another_one_never_sets_its_result(self):
        found = self.results(["y", "x"], (101, b"test y ... FAILED\n"), (0, b"test y ... ok\ntest x ... ok\n"))
        self.assertEqual(found, {"y": "FAILED", "x": "ok"})

    def test_two_ends_of_one_test_are_no_end(self):
        names = [f"t{n}" for n in range(runner.FEW + 1)]
        said = "".join(f"test {name} ... {'FAILED' if name == 't1' else 'ok'}\n" for name in names)
        for forged, name in (("test t1 ... ok\n", "t1"), ("test t0 ... FAILED\n", "t0")):
            found = self.results(names, (101, (forged + said).encode()))
            self.assertEqual(set(names) - set(found), {name})


class LeakTests(unittest.TestCase):
    def test_a_child_that_keeps_the_output_open_ends_with_its_leader(self):
        began = time.monotonic()
        done = runner.run_process([sys.executable, "-c", LEAVES, WAITS], None, dict(os.environ), began + 30)
        self.assertLess(time.monotonic() - began, 20)
        self.assertEqual(done.code, 0)
        until = time.monotonic() + 5
        with self.assertRaises(ProcessLookupError):
            while time.monotonic() < until:
                os.kill(int(done.output), 0)

    def test_all_that_was_said_before_the_end_is_kept(self):
        script = "/bin/sleep 60 & head -c 300000 /dev/zero | tr '\\0' x; echo; echo last"
        began = time.monotonic()
        done = runner.run_process(["/bin/sh", "-c", script], None, PLAIN, began + 30)
        self.assertLess(time.monotonic() - began, 20)
        self.assertEqual((done.code, len(done.output), done.output[-6:]), (0, 300_006, b"\nlast\n"))


class StartedTests(Checked):
    def step(self, programs, code=0, **more):
        shell = Scoped([], part={**part_of("a"), **more}, code=code, programs=programs)
        return self.check(shell, Parted(self))

    def test_the_crates_are_named_only_when_their_tests_started(self):
        started = lines(program(crate="a"))
        for programs, code, told in ((started, 0, True), (started, 1, True), ("", 1, False), ("", 0, False)):
            step, log = self.step(programs, code)
            self.assertEqual((log.startswith("The tests of 1 crate ran here: a."), "part" in step), (told, told), log)

    def test_the_other_crates_are_named_only_when_there_are_others(self):
        for every in (True, False):
            step, log = self.step(lines(program(crate="a")), all=every)
            self.assertEqual(step["part"].get("all", False), every)
            self.assertEqual(runner.OTHERS in log, not every)


class DayTests(Checked):
    def test_a_saved_failure_of_the_base_counts_for_a_day(self):
        for age, asked in ((here.FRESH_S - 60, 2), (here.FRESH_S + 60, 4), (-3600, 4)):
            rig = Here(self).ready()
            self.check(Shell(ONE, on_base=("x",)), rig)
            then = time.time() - age
            os.utime(next(rig.options.known.iterdir()), (then, then))
            shell = Shell(ONE, on_base=("x",))
            step, _ = self.check(shell, rig, job="job-2")
            self.assertEqual((step["result"], len(shell.runs)), ("pass", asked), age)


if __name__ == "__main__":
    unittest.main()
