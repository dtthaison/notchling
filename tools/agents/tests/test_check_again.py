from __future__ import annotations

import os
import time
import unittest
from unittest import mock

import check_here as here
import check_runner as runner

from .programs import program
from .test_check_here import Here, Shell

ONE = [("-p a --lib", "x")]
ONE_LISTED = {"-p a --lib": ["x"]}
TWO = [("-p a --lib", "x"), ("-p b --test all", "y")]


def lines(*programs):
    return "".join(f"{line}\n" for found in programs for line in found)


class Checked(unittest.TestCase):
    def check(self, shell, rig=None, job="job-1"):
        rig = rig or Here(self).ready()
        if job != "job-1":
            rig.drop(job=job, manifest={"kinds": ["full"]})
        content, _ = rig.here(shell, job)
        return content["steps"][0], (rig.root / job / "out/full.log").read_text()


class AgainTests(Checked):
    def test_a_test_that_passes_when_run_again_counts_as_passed_and_is_named(self):
        for passes, tries in (({"x": 1}, 1), ({"x": 2}, 2)):
            shell = Shell(ONE, passes=passes)
            step, log = self.check(shell)
            self.assertEqual((step["result"], step["again"], step.get("excused")), ("pass", ["x"], None))
            self.assertEqual(shell.runs, [("change", ["x"])] * tries)
            self.assertTrue(log.endswith("\nFailed once and passed when run again:\nx\n"), log)

    def test_only_what_fails_three_times_is_asked_of_the_base(self):
        shell = Shell(TWO, on_base=("x", "y"), passes={"y": 1})
        step, log = self.check(shell)
        self.assertEqual((step["result"], step["again"], step["excused"]), ("pass", ["y"], ["x"]))
        self.assertEqual(shell.runs, [("change", ["x"]), ("change", ["y"]), ("change", ["x"]),
                                      ("base", ["x"]), ("base", ["x"])])
        self.assertIn("passed when run again:\ny\n\nAlso fails without this change:\nx\n", log)

    def test_a_few_tests_run_one_by_one_and_many_together(self):
        for count, runs in ((runner.FEW, runner.FEW), (runner.FEW + 1, 1)):
            names = [f"t{n}" for n in range(count)]
            shell = Shell([("-p a --lib", name) for name in names], passes=dict.fromkeys(names, 1))
            step, _ = self.check(shell)
            self.assertEqual((step["again"], len(shell.runs)), (names, runs))

    def test_a_program_that_says_nothing_clear_passes_no_test(self):
        for code, output in ((0, b""), (1, b"test x ... ok\n"), (101, b"test x ... ok\n")):
            shell = Shell(ONE)

            def process(argv, cwd, env, deadline, shell=shell, code=code, output=output):
                done = shell(argv, cwd, env, deadline)
                return runner.Process(code, output) if "--exact" in argv else done

            step, log = self.check(process)
            self.assertEqual((step["result"], step.get("again")), ("fail", None))
            self.assertTrue(log.endswith("not known to fail without this change:\nx\n"), log)

    def test_what_a_failed_test_printed_is_not_taken_for_its_end(self):
        ran = runner.Process(101, b"test x ... FAILED\nfailures:\n---- x stdout ----\ntest x ... ok\n")
        check = mock.Mock(target_words=str.split)
        self.assertEqual(runner.Check.results(check, lambda argv: ran, {"--lib": ["x"]}), {"--lib": {"x": "FAILED"}})


class TwiceTests(Checked):
    def kept(self, rig):
        return sorted(rig.options.known.iterdir()) if rig.options.known.is_dir() else []

    def test_a_test_that_fails_once_on_the_base_is_neither_excused_nor_kept(self):
        rig = Here(self).ready()
        step, log = self.check(Shell(TWO, on_base=("x", "y"), flips=("y",)), rig)
        self.assertEqual((step["result"], step.get("excused")), ("fail", None))
        self.assertTrue(log.endswith("not known to fail without this change:\ny\n"), log)
        self.assertEqual(self.kept(rig), [])

    def test_an_answer_is_kept_only_when_the_changes_programs_are_known_to_have_ended(self):
        for left, answers in ((False, 1), (True, 0)):
            rig = Here(self).ready()
            rig.still_boxed.return_value = left
            with mock.patch.object(here, "ENDING_S", 0):
                step, _ = self.check(Shell(ONE, on_base=("x",)), rig)
            self.assertEqual((step["result"], step["excused"], len(self.kept(rig))), ("pass", ["x"], answers))

    def test_the_programs_are_looked_for_before_the_base_runs(self):
        rig, order = Here(self).ready(), []
        rig.still_boxed.side_effect = lambda *_: order.append("look") or len(order) < 4
        shell = Shell(ONE, on_base=("x",))

        def process(argv, cwd, env, deadline):
            done = shell(argv, cwd, env, deadline)
            if "--exact" in argv:
                order.append(shell.runs[-1][0])
            return done

        self.check(process, rig)
        self.assertEqual(order, ["change", "change", "look", "look", "base", "base"])

    def test_a_program_of_the_box_reads_its_mark_and_not_the_users_home(self):
        able = {(os.getpid(), "mark"), (os.getpid(), "home")}
        for reads, pids, left in (
            (able | {(7, "mark")}, [7], True), (able | {(7, "mark"), (7, "home")}, [7], False),
            (able | {(7, "home")}, [7], False), (able, [7, 8], False), (able, None, True), (set(), [7], True),
        ):
            with mock.patch.object(here, "may_read", lambda pid, path, reads=reads: (pid, path) in reads):
                self.assertEqual(here.still_boxed(pids, "mark", "home"), left, (sorted(reads), pids))


class CountTests(Checked):
    def refused(self, programs, named):
        shell = Shell(ONE, on_base=("x",), programs=programs)
        step, log = self.check(shell)
        self.assertEqual((step["result"], step.get("excused"), shell.runs), ("fail", None, []), log)
        self.assertTrue(log.endswith(f"{named}\n"), log)
        self.assertIn("No failed test was excused", log)

    def test_every_program_must_say_how_it_ended_and_the_number_must_fit_its_list(self):
        good, name = program(failed=["x"]), "Running tests/net.rs (target/debug/deps/x-1)"
        silent = program("tests/net.rs", ended=False)
        for other in (silent, program("tests/net.rs", told=2), program("tests/net.rs", failed=["z"], told=2),
                      [*program("tests/net.rs", failed=["z"]), "  process didn't exit successfully: `x` (signal: 11)"]):
            self.refused(lines(good, other), name)
            self.refused(lines(other, good), name)
        self.refused(lines(good, silent, program("tests/more.rs", ended=False)),
                     f"{name}\nRunning tests/more.rs (target/debug/deps/x-1)")

    def test_a_failed_test_the_list_leaves_out_is_never_hidden(self):
        good, name = program(failed=["x"]), "Running tests/net.rs (target/debug/deps/x-1)"
        self.refused(lines(good, program("tests/net.rs", failed=["z"])), name)
        self.refused(lines(good, program("tests/net.rs", failed=["x"])),
                     f"Running unittests src/lib.rs (target/debug/deps/x-1)\n{name}")
        self.refused(lines(program("tests/net.rs")), runner.NO_LIST)

    def test_a_failed_example_in_the_docs_is_never_excused(self):
        docs = ["   Doc-tests a", "test a/src/lib.rs - f (line 3) ... FAILED", "test result: FAILED. 0 passed; 1 failed;"]
        self.refused(lines(program(failed=["x"]), docs), "Doc-tests a")

    def test_no_word_of_any_program_excuses_nothing(self):
        for text in ("", "noise\n"):
            self.refused(text, runner.NO_PROGRAM)

    def test_what_a_failed_test_printed_is_no_program(self):
        inner = program("tests/inner.rs", ended=False)
        outer = program(failed=["x"])
        at = outer.index("failures:") + 1
        found = runner.programs_in(lines(outer[:at], inner, ["test deep ... FAILED"], outer[at:], program("tests/net.rs")))
        self.assertEqual([(p.name.split()[1], p.failed, p.told) for p in found], [("unittests", ["x"], 1), ("tests/net.rs", [], 0)])

    def test_a_crate_that_was_left_out_says_nothing_and_that_is_well(self):
        text = lines(program(failed=["x"], crate="a"), program("tests/net.rs", ended=False))
        self.assertEqual(runner.uncounted(ONE_LISTED, runner.programs_in(text), True), [])
        self.assertEqual(len(runner.uncounted(ONE_LISTED, runner.programs_in(text), False)), 1)
        text = lines(program(failed=["x"], crate="a"), program("tests/net.rs", crate="b", ended=False))
        self.assertEqual(len(runner.uncounted(ONE_LISTED, runner.programs_in(text), True)), 1)


class GroupTests(unittest.TestCase):
    def test_what_a_finished_command_left_running_ends_before_its_id_is_free(self):
        script = "/bin/sleep 60 >/dev/null 2>&1 & echo $!; exit 7"
        with mock.patch.object(runner.os, "killpg", side_effect=os.killpg) as killed:
            done = runner.run_process(["/bin/sh", "-c", script], None, {"PATH": "/bin:/usr/bin"}, time.monotonic() + 20)
        self.assertEqual((done.code, killed.call_count), (7, 1))
        until = time.monotonic() + 5
        with self.assertRaises(ProcessLookupError):
            while time.monotonic() < until:
                os.kill(int(done.output), 0)


if __name__ == "__main__":
    unittest.main()
