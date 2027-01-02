from __future__ import annotations

import shutil
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path

from . import test_fast_lanes as lanes

ONLY = "target.'cfg(all())'.runner=[\"/bin/sh\", \"/a folder/only.sh\", \"notchling-alpha\", \"--\"]"
WHOLE = "--workspace --locked --no-fail-fast"
FLAKY = "cluster::tests::slow_session_does_not_hold_another"


class ScriptTests(unittest.TestCase):
    setUp = lanes.FastLaneTests.setUp
    base_env = lanes.FastLaneTests.base_env
    git = lanes.FastLaneTests.git
    init_origin_and_clone = lanes.FastLaneTests.init_origin_and_clone
    a_repo = lanes.FastLaneTests._setup_check_repo

    def full(self, repo, **env):
        lanes.make_executable(repo / "tools/test-python.sh", 'echo "suites:$*:" >"$SUITES_RAN"\n')
        self.suites = self.tmp / "suites"
        env = self.base_env(NOTCHLING_CHECK_FLUTTER="0", SUITES_RAN=str(self.suites), **env)
        return subprocess.run([lanes.BASH, str(lanes.CHECK), "--full"], cwd=repo, env=env, capture_output=True,
                              text=True, timeout=30, stdin=subprocess.DEVNULL)

    def cargo(self, calls, word):
        rows = [row.split("|", 2)[2] for row in calls.read_text(encoding="utf-8").splitlines()]
        return [row for row in rows if row.startswith(f"{word} ")]

    def test_a_full_check_runs_only_the_tests_it_is_told_to(self):
        repo, calls = self.a_repo()
        done = self.full(repo, NOTCHLING_CHECK_TESTS=ONLY, NOTCHLING_CHECK_SUITES="ci guard")
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertEqual(self.cargo(calls, "test"), [f"test --config {ONLY} {WHOLE}"])
        self.assertEqual(self.suites.read_text(), "suites:ci guard:\n")
        self.assertEqual(self.cargo(calls, "clippy"), ["clippy --workspace --all-targets --locked -- -D warnings"])
        for step in ("cargo-fmt", "rust-deny", "rust-test", "test-python", "guard-lint", "guard-rules", "locale-gen"):
            self.assertIn(f"PASS {step} ", done.stdout)

    def test_the_tests_it_is_told_to_run_take_the_place_of_the_repositorys_own_runner(self):
        repo, calls = self.a_repo()
        lanes.write_text(repo / ".cargo/config.toml", "[target.'cfg(unix)']\nrunner = [\"tools/test-run.pl\"]\n")
        done = self.full(repo, NOTCHLING_CHECK_TESTS=ONLY)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        same_key = ONLY.replace("cfg(all())", "cfg(unix)")
        self.assertEqual(self.cargo(calls, "test"), [f"test --config {same_key} {WHOLE}"])

    def test_a_full_check_without_tests_of_its_own_still_runs_every_other_step(self):
        repo, calls = self.a_repo()
        done = self.full(repo, NOTCHLING_CHECK_TESTS="0", NOTCHLING_CHECK_SUITES="0")
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertEqual(self.cargo(calls, "test"), [])
        self.assertFalse(self.suites.exists())
        for step in ("rust-test", "test-python"):
            self.assertNotIn(step, done.stdout)
        for step in ("cargo-fmt", "rust-clippy", "rust-deny", "guard-lint", "guard-perf", "protocol-gen"):
            self.assertIn(f"PASS {step} ", done.stdout)

    def test_a_full_check_nobody_narrowed_runs_everything(self):
        repo, calls = self.a_repo()
        done = self.full(repo)
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.assertEqual(self.cargo(calls, "test"), [f"test {WHOLE}"])
        self.assertEqual(self.suites.read_text(), "suites::\n")

    def flaky(self):
        calls = self.tmp / "calls"
        lanes.make_executable(self.stubs / "cargo", textwrap.dedent(f"""\
            #!/usr/bin/env python3
            import sys
            args = sys.argv[1:]
            if args[0] == "test":
                open({str(calls)!r}, "a").write(" ".join(args) + "\\n")
                if "--exact" in args:
                    print("test result: ok. 1 passed; 0 failed; 0 ignored")
                    sys.exit(0)
                print("test {FLAKY} ... FAILED")
                print("error: test failed, to rerun pass `-p notchling-alpha --test all`")
                sys.exit(101)
            """))
        return calls

    def test_a_flaky_test_runs_again_with_the_same_build(self):
        repo, _ = self.a_repo()
        calls = self.flaky()
        for env, wanted in (({"NOTCHLING_CHECK_TESTS": ONLY}, f"--config {ONLY} --workspace --test all"),
                            ({}, "-p notchling-alpha --test all")):
            calls.write_text("")
            done = self.full(repo, **env)
            self.assertIn("FLAKY slow_session_does_not_hold_another", done.stdout)
            self.assertEqual(calls.read_text().splitlines()[1:], [f"test --locked {wanted} -- --exact {FLAKY}"])

    def test_a_flaky_test_is_left_to_the_runner_that_asks_for_the_list(self):
        repo, _ = self.a_repo()
        calls, failed = self.flaky(), self.tmp / "failed.tsv"
        calls.write_text("")
        done = self.full(repo, NOTCHLING_CHECK_FAILED=str(failed))
        self.assertEqual((done.returncode, len(calls.read_text().splitlines())), (3, 1), done.stdout)
        self.assertEqual(failed.read_text(), f"-p notchling-alpha --test all\t{FLAKY}\n")
        self.assertNotIn("FLAKY", done.stdout)

    def test_what_was_built_for_windows_goes_before_a_runners_tests_start(self):
        repo, _ = self.a_repo()
        target, seen = self.tmp / "target", self.tmp / "seen"
        lanes.write_text(repo / "tools/check-windows.sh", 'mkdir -p "$CARGO_TARGET_DIR/x86_64-pc-windows-msvc/debug"\n'
                         'mkdir -p "$CARGO_TARGET_DIR/debug"\n')
        lanes.make_executable(self.stubs / "cargo", textwrap.dedent(f"""\
            #!/usr/bin/env python3
            import os, sys
            if sys.argv[1] == "test":
                open({str(seen)!r}, "w").write(" ".join(sorted(os.listdir(os.environ["CARGO_TARGET_DIR"]))))
            """))
        for env, left in (({"NOTCHLING_CHECK_FAILED": str(self.tmp / "failed.tsv")}, "debug"),
                          ({}, "debug x86_64-pc-windows-msvc")):
            done = self.full(repo, CARGO_TARGET_DIR=str(target), **env)
            self.assertEqual((done.returncode, seen.read_text()), (0, left), done.stdout)
            self.assertIn("PASS check-windows ", done.stdout)

    def test_each_step_says_how_many_tests_passed(self):
        repo, _ = self.a_repo()
        python = "Ran 12 tests in 1s\\n\\nOK (skipped=2)\\nRan 5 tests in 1s\\n\\nOK\\n"
        rust = ("test a ... ok\\ntest result: ok. 7 passed; 0 failed; 1 ignored\\n"
                "test b ... FAILED\\ntest result: FAILED. 30 passed; 1 failed; 0 ignored\\n"
                "error: test failed, to rerun pass `-p notchling-alpha --lib`\\n")
        lanes.make_executable(self.stubs / "cargo", textwrap.dedent(f"""\
            #!/usr/bin/env python3
            import sys
            if sys.argv[1] == "test":
                sys.stdout.write("{rust}")
                sys.exit(101)
            """))
        lanes.make_executable(repo / "tools/test-python.sh", f"printf '{python}'\n")
        env = self.base_env(NOTCHLING_CHECK_FLUTTER="0")
        done = subprocess.run([lanes.BASH, str(lanes.CHECK), "--full"], cwd=repo, env=env, capture_output=True,
                              text=True, timeout=30, stdin=subprocess.DEVNULL)
        lines = done.stdout.splitlines()
        self.assertIn("PASSED: 37 tests of rust-test", lines, done.stdout)
        self.assertIn("PASSED: 15 tests of test-python", lines)
        self.assertEqual(sum(line.startswith("PASSED") for line in lines), 2)

    def told(self, repo, lines, end="sys.exit(101)"):
        said = self.tmp / "said"
        said.write_text("".join(f"{line}\n" for line in lines))
        lanes.make_executable(self.stubs / "cargo", textwrap.dedent(f"""\
            #!/usr/bin/env python3
            import os, signal, sys
            if sys.argv[1] == "test":
                sys.stdout.write(open({str(said)!r}).read())
                sys.stdout.flush()
                {end}
            """))
        failed, programs = self.tmp / "failed.tsv", self.tmp / "programs.txt"
        done = self.full(repo, NOTCHLING_CHECK_FAILED=str(failed), NOTCHLING_CHECK_PROGRAMS=str(programs))
        named = failed.read_text().splitlines() if failed.exists() else []
        return done.returncode, named, programs.read_text().splitlines()

    def test_what_each_test_program_said_of_itself_is_kept_for_the_runner(self):
        kept = ["     Running unittests src/lib.rs (target/debug/deps/alpha-1)", "Started the tests of notchling-alpha",
                "test a::b ... FAILED", "failures:", "failures:",
                "test result: FAILED. 30 passed; 1 failed; 0 ignored",
                "error: test failed, to rerun pass `-p notchling-alpha --lib`",
                "  process didn't exit successfully: `alpha-1` (signal: 6)", "   Doc-tests notchling_alpha",
                "test result: ok. 2 passed; 0 failed; 0 ignored"]
        others = ["   Compiling notchling-alpha v1", "running 31 tests", "test a::c ... ok", "", "    a::b",
                  "---- a::b stdout ----", "said test a::d ... FAILED", "error: 1 target failed:"]
        lines = [line for pair in zip(kept, [*others, "", ""]) for line in pair]
        repo, _ = self.a_repo()
        code, named, programs = self.told(repo, lines)
        self.assertEqual((code, named), (3, ["-p notchling-alpha --lib\ta::b"]))
        self.assertEqual(programs, kept)
        passed = ["test result: ok. 2 passed; 0 failed"]
        self.assertEqual(self.told(repo, passed, end="sys.exit(0)")[2], [*kept, *passed])

    def test_only_a_run_that_came_to_its_end_is_about_its_failed_tests_alone(self):
        failed = ["     Running unittests src/lib.rs (target/debug/deps/alpha-1)", "test a::b ... FAILED",
                  "error: test failed, to rerun pass `-p notchling-alpha --lib`"]
        stopped = "os.kill(os.getpid(), signal.SIGALRM)"
        repo, _ = self.a_repo()
        for lines, end, code in ((failed, "sys.exit(101)", 3), (failed, stopped, 1), (failed, "sys.exit(1)", 1),
                                 ([*failed, "error: doctest failed, to rerun pass `-p notchling-alpha --doc`"],
                                  "sys.exit(101)", 1)):
            self.assertEqual(self.told(repo, lines, end)[0], code, (lines, end))

    def test_the_end_names_the_suite_and_the_test_that_failed(self):
        repo, _ = self.a_repo()
        tests = {"guard": "test_a.A.test_b (at=1)", "ci": None, "sound": None}
        body = ("import os, unittest\nclass A(unittest.TestCase):\n    def test_a(self): pass\n"
                "    def test_b(self):\n        for at in (1, 2):\n            with self.subTest(at=at): self.fail()\n")
        gone = "import os\nos._exit(7)\n"
        for name in tests:
            lanes.write_text(repo / "tools" / name / "tests/__init__.py", "")
            lanes.write_text(repo / "tools" / name / "tests/test_a.py",
                             {"guard": body, "ci": body.replace("self.fail()", "pass")}.get(name, gone))
        for name in ("test-python.sh", "test-temp.sh"):
            shutil.copy(lanes.ROOT / "tools" / name, repo / "tools" / name)
        temp = tempfile.mkdtemp(prefix="nls-")
        self.addCleanup(shutil.rmtree, temp, True)
        env = self.base_env(NOTCHLING_CHECK_FLUTTER="0", NOTCHLING_CHECK_SUITES=" ".join(tests), NOTCHLING_TEST_TEMP=temp)
        done = subprocess.run([lanes.BASH, str(lanes.CHECK), "--full"], cwd=repo, env=env, capture_output=True,
                              text=True, timeout=60, stdin=subprocess.DEVNULL)
        said, _, end = done.stdout.partition("\nFailed Python tests:\n")
        self.assertEqual(done.returncode, 1, done.stdout)
        self.assertIn(" failed (total ", said.splitlines()[-1])
        lines = end.splitlines()
        self.assertEqual(len(lines), 2, end)
        self.assertRegex(lines[0], r"^tools/guard: test_b \(tests\.test_a\.A(\.test_b)?\)$")
        self.assertEqual(lines[1], "tools/sound")

    def test_named_suites_run_alone(self):
        tools = self.tmp / "tree/tools"
        for name in ("guard", "ci"):
            lanes.write_text(tools / name / "tests/__init__.py", "")
            lanes.write_text(tools / name / "tests/test_a.py",
                             "import unittest\nclass A(unittest.TestCase):\n    def test_a(self): pass\n")
        for name in ("test-python.sh", "test-temp.sh"):
            shutil.copy(lanes.ROOT / "tools" / name, tools / name)
        temp = tempfile.mkdtemp(prefix="nls-")
        self.addCleanup(shutil.rmtree, temp, True)
        done = subprocess.run(["/bin/sh", str(tools / "test-python.sh"), "ci"], cwd=self.tmp,
                              env=self.base_env(NOTCHLING_TEST_TEMP=temp), capture_output=True, text=True, timeout=30)
        self.assertEqual((done.returncode, done.stdout), (0, "== tools/ci\n"), done.stderr)
        self.assertIn("Ran 1 test", done.stderr)
