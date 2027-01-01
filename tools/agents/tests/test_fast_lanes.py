from __future__ import annotations

import os
import shutil
import stat
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
CHECK = ROOT / "tools" / "check.sh"
LANE = ROOT / "tools" / "lane.sh"
FLAKY = ROOT / "tools" / "flaky-tests.txt"
BASH = "/bin/bash"

EXPECTED_FLAKY = {
    "interrupt_is_sigint_and_a_stop_is_not_a_failure",
    "a_second_claim_on_one_machine_is_refused_until_the_first_ends",
    "the_sixth_plan_run_of_a_day_is_capped_and_the_next_day_runs_again",
    "a_fenced_session_is_denied_a_write_with_no_daemon",
    "push_never_blocks_when_writer_stalls",
    "a_cap_victim_is_published_in_order",
    "slow_session_does_not_hold_another",
    "never_approves_it_itself",
    "dispatch_from_a_client_sends_code_straight_to_the_worker",
    "odd_input_passes_with_exit_0_and_no_output",
    "scan_50k_is_fast",
    "a_helper_past_eighty_calls_is_noted_once",
    "closed_port_says_refused",
    "a_stopped_daemon_holds_no_file_under_its_data_folder",
    "a_retried_open_returns_the_same_question_and_says_nothing_twice",
    "a_terminal_codex_login_during_an_asked_add_is_never_placed_or_named",
    "stat_pick_nearest_names_the_base",
    "pick_nearest_cached_runs_no_rev_list",
    "unrelated_lane_has_no_base_and_no_work_read",
    "timed_out_reads_fill_the_cache",
    "second_call_inside_15s_runs_no_status",
}


def make_executable(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")
    path.chmod(path.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)


def write_text(path: Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


class FastLaneTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp(prefix="nl-fast-lane-"))
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.home = self.tmp / "home"
        self.home.mkdir()
        self.stubs = self.tmp / "stubs"
        self.stubs.mkdir()

    def base_env(self, **extra: str) -> dict[str, str]:
        sys_path = os.environ.get("PATH", "/usr/bin:/bin")
        env = {
            "HOME": str(self.home),
            "PATH": f"{self.stubs}:{sys_path}",
            "TMPDIR": str(self.tmp),
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_CONFIG_NOSYSTEM": "1",
        }
        env.update(extra)
        return env

    def git(self, cwd: Path, *args: str) -> str:
        res = subprocess.run(
            ["git", *args],
            cwd=cwd,
            env=self.base_env(),
            capture_output=True,
            text=True,
            check=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        return res.stdout.strip()

    def init_origin_and_clone(self) -> tuple[Path, Path]:
        origin = self.tmp / "origin.git"
        repo = self.tmp / "repo"
        subprocess.run(
            ["git", "init", "--bare", str(origin)],
            env=self.base_env(),
            check=True,
            capture_output=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.git(origin, "symbolic-ref", "HEAD", "refs/heads/main")
        subprocess.run(
            ["git", "clone", str(origin), str(repo)],
            env=self.base_env(),
            check=True,
            capture_output=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.git(repo, "checkout", "-B", "main")
        self.git(repo, "config", "user.name", "Test")
        self.git(repo, "config", "user.email", "test@example.invalid")
        self.git(repo, "config", "commit.gpgsign", "false")
        return origin, repo

    def test_flaky_tests_file_lists_expected_names(self) -> None:
        self.assertTrue(FLAKY.is_file())
        entries = set()
        for raw in FLAKY.read_text(encoding="utf-8").splitlines():
            cleaned = raw.split("#", 1)[0].strip()
            if cleaned:
                entries.add(cleaned)
        self.assertEqual(entries, EXPECTED_FLAKY)

    def test_check_help_is_deterministic_and_unknown_arg_fails(self) -> None:
        r1 = subprocess.run(
            [BASH, str(CHECK), "--help"],
            cwd=self.tmp,
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        r2 = subprocess.run(
            [BASH, str(CHECK), "--help"],
            cwd=self.tmp,
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(r1.returncode, 0, r1.stderr)
        self.assertEqual(r1.stdout, r2.stdout)
        self.assertIn("--changed", r1.stdout)
        self.assertIn("--full", r1.stdout)

        for bad in ([], ["--bogus"], ["--full", "extra"]):
            bad_res = subprocess.run(
                [BASH, str(CHECK), *bad],
                cwd=self.tmp,
                env=self.base_env(),
                capture_output=True,
                text=True,
                timeout=30,
                stdin=subprocess.DEVNULL,
            )
            self.assertEqual(bad_res.returncode, 2, bad)

    def _setup_check_repo(self) -> tuple[Path, Path]:
        _, repo = self.init_origin_and_clone()
        write_text(
            repo / "crates/alpha/Cargo.toml",
            '[package]\nname = "notchling-alpha"\nversion = "0.1.0"\n',
        )
        write_text(repo / "crates/alpha/src/lib.rs", "pub fn a() {}\n")
        write_text(repo / "crates/alpha/tests/smoke.rs", "#[test]\nfn t() {}\n")
        write_text(
            repo / "crates/beta/Cargo.toml",
            '[package]\nname = "notchling-beta"\nversion = "0.1.0"\n',
        )
        write_text(repo / "crates/beta/src/lib.rs", "pub fn b() {}\n")
        write_text(repo / "tools/strip_comments.py", "import sys\nsys.exit(0)\n")
        write_text(repo / "tools/guard/guard/__init__.py", "")
        write_text(repo / "tools/guard/guard/__main__.py", "import sys\nsys.exit(0)\n")
        write_text(repo / "tools/locale/gen.py", "import sys\nsys.exit(0)\n")
        write_text(repo / "tools/protocol/gen.py", "import sys\nsys.exit(0)\n")
        write_text(repo / "locales/en/app.ftl", "hello = Hello\n")
        self.git(repo, "add", "-A")
        self.git(repo, "commit", "-m", "initial")
        self.git(repo, "push", "-u", "origin", "main")
        calls = self.tmp / "cargo-calls.log"
        make_executable(
            self.stubs / "cargo",
            textwrap.dedent(
                f"""\
                #!/usr/bin/env python3
                import os, sys
                with open({str(calls)!r}, "a", encoding="utf-8") as fh:
                    fh.write(
                        os.environ.get("CARGO_TARGET_DIR", "")
                        + "|"
                        + os.environ.get("CARGO_INCREMENTAL", "")
                        + "|"
                        + " ".join(sys.argv[1:])
                        + "\\n"
                    )
                sys.exit(0)
                """
            ),
        )
        return repo, calls

    def test_check_changed_picks_touched_crates_and_conditional_checks(self) -> None:
        repo, calls = self._setup_check_repo()
        self.git(repo, "checkout", "-b", "agent/my-feat")
        write_text(repo / "crates/alpha/src/lib.rs", "pub fn a() -> i32 { 1 }\n")
        write_text(repo / "crates/alpha/tests/smoke.rs", "#[test]\nfn t() { assert!(true); }\n")
        write_text(repo / "locales/en/app.ftl", "hello = Hi\n")

        res = subprocess.run(
            [BASH, str(CHECK), "--changed"],
            cwd=repo,
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
        self.assertIn("PASS clippy:notchling-alpha ", res.stdout)
        self.assertIn("PASS test:notchling-alpha ", res.stdout)
        self.assertIn("PASS itest:notchling-alpha:smoke ", res.stdout)
        self.assertIn("PASS cargo-fmt ", res.stdout)
        self.assertIn("PASS strip-comments ", res.stdout)
        self.assertIn("PASS guard-lint ", res.stdout)
        self.assertIn("PASS locale-gen ", res.stdout)
        self.assertNotIn("notchling-beta", res.stdout)
        self.assertNotIn("protocol-gen", res.stdout)
        self.assertNotIn("test-python", res.stdout)
        self.assertNotIn("phone-analyze", res.stdout)
        self.assertIn("Summary:", res.stdout)

        logged = calls.read_text(encoding="utf-8").splitlines()
        self.assertTrue(len(logged) >= 4, logged)
        for row in logged:
            target_dir, incr, _ = row.split("|", 2)
            self.assertEqual(target_dir, "/tmp/nl-target-agent-my-feat")
            self.assertEqual(incr, "0")

    def test_check_changed_runs_every_program_of_a_crate_without_a_library(self) -> None:
        repo, calls = self._setup_check_repo()
        (repo / "crates/alpha/src/lib.rs").unlink()
        write_text(repo / "crates/alpha/src/main.rs", "fn main() {}\n")
        res = subprocess.run([BASH, str(CHECK), "--changed"], cwd=repo, env=self.base_env(), capture_output=True,
                             text=True, timeout=30, stdin=subprocess.DEVNULL)
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
        tests = [row.split("|", 2)[2] for row in calls.read_text(encoding="utf-8").splitlines() if "|test " in row]
        self.assertEqual(tests, ["test -p notchling-alpha --bins --locked --no-fail-fast"])

    def test_check_changed_runs_the_folded_test_binary_for_a_file_in_tests_all(self) -> None:
        repo, _ = self._setup_check_repo()
        write_text(repo / "crates/alpha/tests/all/main.rs", "mod foo;\n")
        write_text(repo / "crates/alpha/tests/all/foo.rs", "#[test]\nfn t() {}\n")
        write_text(repo / "crates/alpha/tests/globals/main.rs", "mod bar;\n")
        write_text(repo / "crates/alpha/tests/globals/bar.rs", "#[test]\nfn t() {}\n")
        self.git(repo, "add", "-A")
        self.git(repo, "commit", "-m", "folded")
        self.git(repo, "push", "origin", "main")
        self.git(repo, "checkout", "-b", "agent/folded")
        write_text(repo / "crates/alpha/tests/all/foo.rs", "#[test]\nfn t() { assert!(true); }\n")
        write_text(repo / "crates/alpha/tests/globals/bar.rs", "#[test]\nfn t() { assert!(true); }\n")

        res = subprocess.run(
            [BASH, str(CHECK), "--changed"],
            cwd=repo,
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
        self.assertIn("PASS itest:notchling-alpha:all ", res.stdout)
        self.assertIn("PASS itest:notchling-alpha:globals ", res.stdout)
        self.assertNotIn("itest:notchling-alpha:smoke", res.stdout)

    def test_check_runs_all_steps_on_failure_and_retries_flaky_tests(self) -> None:
        repo, _ = self._setup_check_repo()
        self.git(repo, "checkout", "-b", "agent/flaky-check")
        write_text(repo / "crates/alpha/src/lib.rs", "pub fn a() -> i32 { 2 }\n")
        write_text(
            repo / "tools/strip_comments.py",
            "import sys\nfor i in range(1, 51):\n    print(f'bad-line-{i}')\nsys.exit(1)\n",
        )
        state = self.tmp / "flaky-count"
        make_executable(
            self.stubs / "cargo",
            textwrap.dedent(
                f"""\
                #!/usr/bin/env python3
                import pathlib, sys
                args = sys.argv[1:]
                if args and args[0] == "test":
                    if "--exact" in args:
                        assert "-p" in args and "notchling-alpha" in args, args
                        assert "cluster::tests::slow_session_does_not_hold_another" in args, args
                        print("test cluster::tests::slow_session_does_not_hold_another ... ok")
                        print("test result: ok. 1 passed; 0 failed; 0 ignored")
                        sys.exit(0)
                    p = pathlib.Path({str(state)!r})
                    if not p.exists():
                        p.write_text("1", encoding="utf-8")
                        print("     Running unittests src/lib.rs (target/debug/deps/alpha)")
                        print("test cluster::tests::slow_session_does_not_hold_another ... FAILED")
                        print("error: test failed, to rerun pass `--lib`")
                        sys.exit(101)
                sys.exit(0)
                """
            ),
        )

        failed = self.tmp / "failed.tsv"
        for listed, rescued in (({}, True), ({"NOTCHLING_CHECK_FAILED": str(failed)}, False)):
            state.unlink(missing_ok=True)
            res = subprocess.run([BASH, str(CHECK), "--changed"], cwd=repo, env=self.base_env(**listed),
                                 capture_output=True, text=True, timeout=30, stdin=subprocess.DEVNULL)
            self.assertEqual(res.returncode, 1, res.stdout + res.stderr)
            self.assertEqual("FLAKY slow_session_does_not_hold_another" in res.stdout, rescued, res.stdout)
            self.assertIn(f"{'PASS' if rescued else 'FAIL'} test:notchling-alpha ", res.stdout)
            self.assertIn("FAIL strip-comments ", res.stdout)
            self.assertIn("PASS guard-lint ", res.stdout)
            self.assertNotIn("bad-line-10\n", res.stdout)
            self.assertIn("bad-line-11\n", res.stdout)
            self.assertIn("bad-line-50\n", res.stdout)
            self.assertEqual(failed.exists(), not rescued)
        self.assertEqual(failed.read_text(),
                         "-p notchling-alpha --lib\tcluster::tests::slow_session_does_not_hold_another\n"
                         "-\tstrip-comments\n-\ttest-python\n")

    def test_a_step_that_passed_says_how_many_of_its_tests_did_not_run(self) -> None:
        repo, _ = self._setup_check_repo()
        self.git(repo, "checkout", "-b", "agent/skips")
        make_executable(repo / "tools/test-python.sh",
                        "echo 'OK (skipped=14)'; echo OK; echo 'OK (skipped=2, expected failures=1)'\n")
        write_text(repo / "tools/new.py", "x = 1\n")
        make_executable(self.stubs / "cargo", "#!/bin/sh\nexit 0\n")
        res = subprocess.run([BASH, str(CHECK), "--changed"], cwd=repo, env=self.base_env(), capture_output=True,
                             text=True, timeout=30, stdin=subprocess.DEVNULL)
        lines = res.stdout.splitlines()
        self.assertIn("NOT RUN: 16 tests of test-python can't run here", lines, res.stdout + res.stderr)
        self.assertEqual(sum(line.startswith("NOT RUN") for line in lines), 1)

    def test_check_unlisted_test_failure_is_not_rescued(self) -> None:
        repo, _ = self._setup_check_repo()
        self.git(repo, "checkout", "-b", "agent/real-fail")
        write_text(repo / "crates/alpha/src/lib.rs", "pub fn a() -> i32 { 3 }\n")
        make_executable(
            self.stubs / "cargo",
            textwrap.dedent(
                """\
                #!/usr/bin/env python3
                import sys
                args = sys.argv[1:]
                if args and args[0] == "test":
                    print("     Running unittests src/lib.rs (target/debug/deps/alpha)")
                    print("test broken_logic_test ... FAILED")
                    print("error: test failed, to rerun pass `--lib`")
                    sys.exit(101)
                sys.exit(0)
                """
            ),
        )
        res = subprocess.run(
            [BASH, str(CHECK), "--changed"],
            cwd=repo,
            env=self.base_env(NOTCHLING_CHECK_FAILED=str(self.tmp / "failed.tsv")),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(res.returncode, 3, res.stdout + res.stderr)
        self.assertNotIn("FLAKY", res.stdout)
        self.assertIn("FAIL test:notchling-alpha ", res.stdout)
        self.assertEqual((self.tmp / "failed.tsv").read_text(), "-p notchling-alpha --lib\tbroken_logic_test\n")
        unlisted = subprocess.run([BASH, str(CHECK), "--changed"], cwd=repo, env=self.base_env(),
                                  capture_output=True, text=True, timeout=30, stdin=subprocess.DEVNULL)
        self.assertEqual(unlisted.returncode, 1, unlisted.stdout + unlisted.stderr)

    def test_lane_dry_run_is_deterministic_and_writes_nothing(self) -> None:
        _, repo = self.init_origin_and_clone()
        write_text(repo / ".notchling" / "lane.json", '{"checkChanged": "true"}')
        write_text(repo / "README.md", "hi\n")
        self.git(repo, "add", "-A")
        self.git(repo, "commit", "-m", "init")
        self.git(repo, "push", "-u", "origin", "main")

        task = self.tmp / "42-add-widget.md"
        write_text(task, "# Add fast widget\n\nBuild the widget.\n")

        r1 = subprocess.run(
            [BASH, str(LANE), str(task), "--dry-run"],
            cwd=repo,
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        r2 = subprocess.run(
            [BASH, str(LANE), "--dry-run", str(task)],
            cwd=repo,
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(r1.returncode, 0, r1.stderr)
        self.assertEqual(r1.stdout, r2.stdout)
        self.assertIn("subject: Add fast widget\n", r1.stdout)
        self.assertIn("branch: agent/42-add-widget\n", r1.stdout)
        self.assertIn("tool: codex\n", r1.stdout)
        self.assertIn("model: gpt-6.2-sol\n", r1.stdout)
        self.assertFalse((repo / ".claude" / "worktrees").exists())

        bare_dry = subprocess.run(
            [BASH, str(LANE), "--dry-run"],
            cwd=repo,
            env=self.base_env(),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(bare_dry.returncode, 0, bare_dry.stderr)

    def test_lane_reads_lane_json_in_any_repo_and_stops_without_checks(self) -> None:
        scratch = self.tmp / "scratch"
        scratch.mkdir()
        subprocess.run(
            ["git", "init", "-q", str(scratch)],
            env=self.base_env(),
            check=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        task = self.tmp / "do-thing.md"
        write_text(task, "# Do a thing\n\nbody\n")

        def dry() -> subprocess.CompletedProcess:
            return subprocess.run(
                [BASH, str(LANE), str(task), "--dry-run"],
                cwd=scratch,
                env=self.base_env(),
                capture_output=True,
                text=True,
                timeout=30,
                stdin=subprocess.DEVNULL,
            )

        missing = dry()
        self.assertEqual(missing.returncode, 2)
        self.assertIn("lane.json", missing.stderr)

        write_text(
            scratch / ".notchling" / "lane.json",
            '{"checkChanged": "true", "branchPrefix": "bot/", "base": "upstream/dev", "rules": "CLAUDE.md"}',
        )
        res = dry()
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertIn("branch: bot/do-thing\n", res.stdout)
        self.assertIn("&& true)", res.stdout)
        self.assertIn("base: upstream/dev\n", res.stdout)
        self.assertIn("Read .task.md and CLAUDE.md first", res.stdout)
        self.assertIn("gh pr create --draft --base dev --head bot/do-thing", res.stdout)
        self.assertNotIn("crates/AGENTS.md", res.stdout)
        self.assertFalse((scratch / ".claude").exists())

        write_text(
            scratch / ".notchling" / "lane.json",
            '{"checkChanged": "true", "prGh": "tools/gh-bot.sh"}',
        )
        bot = dry()
        self.assertEqual(bot.returncode, 0, bot.stderr)
        self.assertIn("step 5: tools/gh-bot.sh pr create --draft", bot.stdout)

        write_text(scratch / ".notchling" / "lane.json", "[1")
        broken = dry()
        self.assertEqual(broken.returncode, 2)
        self.assertIn("lane.json", broken.stderr)

    def test_lane_json_check_command_runs_in_worktree(self) -> None:
        origin, repo = self.init_origin_and_clone()
        write_text(repo / ".notchling" / "lane.json", '{"checkChanged": "test -f feature.txt"}')
        write_text(repo / "README.md", "hi\n")
        self.git(repo, "add", "-A")
        self.git(repo, "commit", "-m", "base")
        self.git(repo, "push", "-u", "origin", "main")
        task = self.tmp / "ship-it.md"
        write_text(task, "# Ship it\n")
        fake_nl = self.tmp / "fake-notchling"
        make_executable(
            fake_nl,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = --folder ] && f=\"$2\"; shift; done\necho x > \"$f/feature.txt\"\n",
        )
        make_executable(self.stubs / "gh", "#!/bin/sh\necho https://example.invalid/pr/7\n")
        res = subprocess.run(
            [BASH, str(LANE), str(task)],
            cwd=repo,
            env=self.base_env(NOTCHLING_BIN=str(fake_nl)),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
        self.assertEqual(res.stdout.strip(), "https://example.invalid/pr/7")
        files = self.git(origin, "ls-tree", "-r", "--name-only", "refs/heads/agent/ship-it").splitlines()
        self.assertIn("feature.txt", files)

    def _setup_lane_repo(self) -> tuple[Path, Path, Path]:
        origin, repo = self.init_origin_and_clone()
        make_executable(
            repo / "tools/check.sh",
            textwrap.dedent(
                """\
                #!/bin/bash
                set -euo pipefail
                if [[ -f feature.txt ]] && grep -q '^fixed$' feature.txt; then
                  echo "PASS feature 0s"
                  exit 0
                fi
                i=1
                while [[ $i -le 150 ]]; do
                  echo "check-fail-line-$i"
                  i=$((i + 1))
                done
                exit 1
                """
            ),
        )
        self.git(repo, "add", "-A")
        self.git(repo, "commit", "-m", "base")
        self.git(repo, "push", "-u", "origin", "main")
        task = self.tmp / "add-widget.md"
        write_text(task, "# Add fast widget\n\nDetailed spec text.\n")
        return origin, repo, task

    def test_lane_closed_loop_retries_commits_excludes_and_opens_draft_pr(self) -> None:
        origin, repo, task = self._setup_lane_repo()
        fake_nl = self.tmp / "fake-notchling"
        calls_file = self.tmp / "delegate-calls.txt"
        pr_record = self.tmp / "gh-pr.txt"

        make_executable(
            fake_nl,
            textwrap.dedent(
                f"""\
                #!/usr/bin/env python3
                import pathlib, sys
                args = sys.argv[1:]
                folder = pathlib.Path(args[args.index("--folder") + 1])
                brief = args[-1]
                rec = pathlib.Path({str(calls_file)!r})
                n = len(rec.read_text().splitlines()) if rec.exists() else 0
                with rec.open("a", encoding="utf-8") as fh:
                    fh.write(f"{{args[1]}}|{{args[args.index('--model') + 1]}}\\n")
                if n == 0:
                    assert (folder / ".task.md").is_file()
                    (folder / "feature.txt").write_text("broken\\n", encoding="utf-8")
                else:
                    assert "Fix only these failures:" in brief, brief
                    assert "check-fail-line-150" in brief, brief
                    assert "check-fail-line-30\\n" not in brief, brief
                    (folder / "feature.txt").write_text("fixed\\n", encoding="utf-8")
                sys.exit(0)
                """
            ),
        )
        make_executable(
            self.stubs / "gh",
            textwrap.dedent(
                f"""\
                #!/usr/bin/env python3
                import pathlib, sys
                args = sys.argv[1:]
                assert args[:3] == ["pr", "create", "--draft"], args
                assert "--base" in args and args[args.index("--base") + 1] == "main", args
                body_file = pathlib.Path(args[args.index("--body-file") + 1])
                pathlib.Path({str(pr_record)!r}).write_text(body_file.read_text(encoding="utf-8"), encoding="utf-8")
                print("https://example.invalid/pr/99")
                """
            ),
        )

        res = subprocess.run(
            [BASH, str(LANE), str(task)],
            cwd=repo,
            env=self.base_env(NOTCHLING_BIN=str(fake_nl)),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
        self.assertEqual(res.stdout.strip(), "https://example.invalid/pr/99")

        wt = repo / ".claude" / "worktrees" / "add-widget"
        self.assertTrue((wt / ".lane" / "lane.log").is_file())
        check_1 = (wt / ".lane" / "check-1.log").read_text(encoding="utf-8").splitlines()
        self.assertEqual(len(check_1), 120)

        subj = self.git(origin, "log", "-1", "--format=%s", "refs/heads/agent/add-widget")
        self.assertEqual(subj, "Add fast widget")
        files = self.git(origin, "ls-tree", "-r", "--name-only", "refs/heads/agent/add-widget").splitlines()
        self.assertIn("feature.txt", files)
        self.assertNotIn(".task.md", files)
        self.assertFalse(any(f.startswith(".lane") for f in files), files)

        body = pr_record.read_text(encoding="utf-8")
        self.assertIn("Detailed spec text.", body)
        self.assertIn("PASS feature 0s", body)

    def test_lane_quota_switches_agy_to_codex_and_exits_3_when_both_fail(self) -> None:
        _, repo, task = self._setup_lane_repo()
        fake_nl = self.tmp / "fake-notchling"
        make_executable(
            fake_nl,
            textwrap.dedent(
                """\
                #!/usr/bin/env python3
                import pathlib, sys
                args = sys.argv[1:]
                tool = args[1]
                model = args[args.index("--model") + 1]
                folder = pathlib.Path(args[args.index("--folder") + 1])
                if tool == "agy":
                    sys.stderr.write("Account usage limit reached; try later.\\n")
                    sys.exit(1)
                assert tool == "codex" and model == "gpt-6.2-sol", (tool, model)
                (folder / "feature.txt").write_text("fixed\\n", encoding="utf-8")
                sys.exit(0)
                """
            ),
        )
        make_executable(self.stubs / "gh", "#!/bin/sh\necho https://example.invalid/pr/100\n")

        ok = subprocess.run(
            [BASH, str(LANE), str(task), "--tool", "agy", "--branch", "agent/quota-ok"],
            cwd=repo,
            env=self.base_env(NOTCHLING_BIN=str(fake_nl)),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(ok.returncode, 0, ok.stdout + ok.stderr)
        lane_log = (repo / ".claude/worktrees/quota-ok/.lane/lane.log").read_text(encoding="utf-8")
        self.assertIn("switching tool agy -> codex", lane_log)

        make_executable(
            fake_nl,
            "#!/bin/sh\necho \"can't run now: quota exhausted\" >&2\nexit 1\n",
        )
        both_fail = subprocess.run(
            [BASH, str(LANE), str(task), "--tool", "agy", "--branch", "agent/quota-both"],
            cwd=repo,
            env=self.base_env(NOTCHLING_BIN=str(fake_nl)),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(both_fail.returncode, 3, both_fail.stdout + both_fail.stderr)

    def test_lane_exhausted_rounds_commits_nothing_and_exits_2(self) -> None:
        _, repo, task = self._setup_lane_repo()
        fake_nl = self.tmp / "fake-notchling"
        make_executable(
            fake_nl,
            textwrap.dedent(
                """\
                #!/usr/bin/env python3
                import pathlib, sys
                args = sys.argv[1:]
                folder = pathlib.Path(args[args.index("--folder") + 1])
                (folder / "feature.txt").write_text("still-broken\\n", encoding="utf-8")
                sys.exit(0)
                """
            ),
        )
        res = subprocess.run(
            [BASH, str(LANE), str(task), "--rounds", "2", "--branch", "agent/give-up"],
            cwd=repo,
            env=self.base_env(NOTCHLING_BIN=str(fake_nl)),
            capture_output=True,
            text=True,
            timeout=30,
            stdin=subprocess.DEVNULL,
        )
        self.assertEqual(res.returncode, 2, res.stdout + res.stderr)
        wt = repo / ".claude" / "worktrees" / "give-up"
        self.assertIn(str(wt), res.stdout)
        self.assertIn(str(wt / ".lane"), res.stdout)
        self.assertEqual(self.git(wt, "rev-parse", "HEAD"), self.git(repo, "rev-parse", "origin/main"))


if __name__ == "__main__":
    unittest.main()
