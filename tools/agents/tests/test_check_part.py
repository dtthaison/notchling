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

    def test_a_flaky_test_runs_again_with_the_same_build(self):
        repo, _ = self.a_repo()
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
        for env, wanted in (({"NOTCHLING_CHECK_TESTS": ONLY}, f"--config {ONLY} --workspace --test all"),
                            ({}, "-p notchling-alpha --test all")):
            calls.write_text("")
            done = self.full(repo, **env)
            self.assertIn("FLAKY slow_session_does_not_hold_another", done.stdout)
            self.assertEqual(calls.read_text().splitlines()[1:], [f"test --locked {wanted} -- --exact {FLAKY}"])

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
