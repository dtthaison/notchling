from __future__ import annotations

import unittest
from pathlib import Path

import check_runner as runner

from .programs import program
from .test_check_again import ONE, Checked, lines
from .test_check_here import Shell, unboxed
from .test_check_part_run import SCRIPT, Parted

SAID = b"""PASS cargo-fmt 3s
FAIL rust-deny 9s
error: RUSTSEC
FAIL rust-test 812s
PASSED: 11 tests of rust-test
test x ... FAILED
FAIL cargo-fmt 1s
FAIL other 1s

Summary:
STATUS  TIME      STEP
PASS    3s        cargo-fmt
FAIL    9s        rust-deny
FAIL    812s      rust-test
1 passed, 2 failed (total 824s)
"""
BOTH = [*ONE, ("-", "rust-deny")]


class SaysTests(Checked):
    def said(self, failed, text=SAID, **more):
        shell = Shell(failed, **more)

        def process(argv, cwd, env, deadline):
            done = shell(argv, cwd, env, deadline)
            return runner.Process(done.code, text) if unboxed(argv)[0] == "/bin/bash" else done

        step, log = self.check(process)
        return step, log.encode()

    def test_a_step_whose_failed_tests_are_all_cleared_passed_and_the_check_fails_through_the_other_one(self):
        for more in ({"on_base": ("x",)}, {"passes": {"x": 1}}):
            step, log = self.said(BOTH, code=runner.ANY_STEP, **more)
            self.assertEqual(step["result"], "fail")
            cleared = SAID.replace(b"FAIL rust-test", b"PASS rust-test").replace(b"FAIL    812s", b"PASS    812s")
            self.assertTrue(log.startswith(cleared.replace(b"1 passed, 2 failed", b"2 passed, 1 failed")), log.decode())

    def test_a_check_that_passes_shows_no_failed_step(self):
        text = SAID.replace(b"FAIL rust-deny", b"PASS rust-deny").replace(b"FAIL    9s", b"PASS    9s")
        step, log = self.said(ONE, text.replace(b"1 passed, 2 failed", b"2 passed, 1 failed"), on_base=("x",))
        self.assertEqual(step["result"], "pass")
        self.assertIn(b"PASS    812s      rust-test\n3 passed, 0 failed (total 824s)\n", log)

    def test_a_step_that_was_not_cleared_stays_as_the_script_said(self):
        for failed, text, more in ((BOTH, SAID, {}), ([("-", "rust-test"), ("-", "rust-deny")], SAID, {}),
                                   (BOTH, SAID.partition(b"\nSummary")[0] + b"\n", {"on_base": ("x",)})):
            step, log = self.said(failed, text, code=runner.ANY_STEP, **more)
            self.assertEqual(step["result"], "fail")
            self.assertTrue(log.startswith(text), log.decode())


class ListTests(Checked):
    def step(self, harm=None, kind="full", programs=None):
        rig, shell = Parted(self, script=SCRIPT, scope=None), Shell(code=0, programs=programs)
        rig.drop(job="job-2", manifest={"kinds": [kind]})

        def process(argv, cwd, env, deadline):
            done = shell(argv, cwd, env, deadline)
            if unboxed(argv)[0] == "/bin/bash" and harm:
                harm(Path(env[runner.PROGRAMS]), rig.tmp / "away")
            return done

        content, _ = rig.here(process, "job-2")
        return content["steps"][0]["result"], (rig.root / f"job-2/out/{kind}.log").read_text()

    def test_a_list_of_programs_that_cant_be_read_never_passes_a_check(self):
        def linked(file, away):
            file.replace(away)
            file.symlink_to(away)

        def long(file, _):
            file.write_text(lines(program()) + "\n" * runner.MAX_FILE)

        for harm in (linked, long):
            for kind in ("full", "docs"):
                result, log = self.step(harm, kind)
                self.assertEqual(result, "fail", harm)
                self.assertTrue(log.endswith(f"{runner.UNCLEAR}\n{runner.NO_PROGRAM}\n"), log)

    def test_a_full_check_that_runs_tests_must_name_its_programs(self):
        self.assertEqual(self.step()[0], "pass")
        for harm, programs in ((lambda file, _: file.unlink(), None), (None, "")):
            result, log = self.step(harm, programs=programs)
            self.assertEqual(result, "fail")
            self.assertTrue(log.endswith(f"{runner.UNCLEAR}\n{runner.NO_PROGRAM}\n"), log)
            self.assertEqual(self.step(harm, "docs", programs)[0], "pass")


class GluedTests(unittest.TestCase):
    def test_a_program_that_starts_right_after_another_ones_words_is_its_own(self):
        quiet = program(crate="a", ended=False)
        for next_one in (program("tests/net.rs", crate="b"), program("tests/net.rs", crate="a")):
            found = runner.programs_in(lines(quiet, next_one[1:]))
            self.assertEqual([(p.crate, p.told) for p in found], [("a", None), (next_one[1][len(runner.STARTED):], 0)])
            self.assertEqual(runner.uncounted({}, found, True), [quiet[0].strip()])


if __name__ == "__main__":
    unittest.main()
