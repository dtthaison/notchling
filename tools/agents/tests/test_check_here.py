from __future__ import annotations

import io
import json
import os
import subprocess
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import check_runner as runner
from .test_check_runner import Fakes, Rig, commit, git


class Here(Rig):
    def __init__(self, case, **more):
        super().__init__(case, **more)
        self.build = self.tmp / "build"
        self.build.mkdir()

    def here(self, process=None, job="job-1"):
        process = process or Fakes()
        content = runner.run_here(self.root / job, self.cache, self.build, 3, self.home, process)
        return content, process

    def fetch(self, process=None, job="job-1"):
        process = process or Fakes()
        return runner.fetch_here(self.root / job, self.cache, self.home, process), process


class Shell(Fakes):
    def __init__(self, failed, on_base=(), code=1):
        super().__init__({"bash": code})
        self.failed = failed
        self.on_base = on_base

    def __call__(self, argv, cwd, env, deadline):
        done = super().__call__(argv, cwd, env, deadline)
        if argv[0] == "/bin/bash":
            Path(env["NOTCHLING_CHECK_FAILED"]).write_text("".join(f"{t}\t{n}\n" for t, n in self.failed))
        if argv[:2] == ["cargo", "test"]:
            names = argv[argv.index("--exact") + 1:]
            lines = [f"test {n} ... {'FAILED' if n in self.on_base else 'ok'}" for n in names]
            return runner.Process(101 if self.on_base else 0, "\n".join(lines).encode())
        return done


class RunHereTests(unittest.TestCase):
    def test_a_check_here_has_its_own_home_the_given_build_folder_and_half_the_cores(self):
        rig = Here(self)
        rig.drop(manifest={"kinds": ["full"]})
        rig.warm_cache(rig.locks())
        content, fakes = rig.here()
        self.assertEqual([(s["name"], s["result"]) for s in content["steps"]], [("full", "pass")])
        env = fakes.envs[[c[0] for c in fakes.calls].index("/bin/bash")]
        work = rig.root / "job-1/work"
        self.assertEqual(env["HOME"], str(work / "home"))
        self.assertEqual(env["TMPDIR"], str(work / "tmp"))
        self.assertEqual(env["CARGO_TARGET_DIR"], str(rig.build))
        self.assertEqual(env["RUSTUP_HOME"], str(rig.home / ".rustup"))
        self.assertTrue(env["PATH"].startswith(str(rig.home / ".cargo/bin")))
        self.assertEqual((env["CARGO_BUILD_JOBS"], env["RUST_TEST_THREADS"]), ("3", "3"))
        self.assertTrue((rig.root / "job-1/out/full.log").is_file())

    def test_a_repro_here_is_not_fenced_twice(self):
        rig = Here(self)
        test = {"kind": "cargo", "package": "p", "filter": "a::b"}
        rig.drop(manifest={"kinds": ["repro_branch"], "test": test})
        rig.warm_cache(rig.locks())
        _, fakes = rig.here()
        self.assertIn("cargo", [c[0] for c in fakes.calls])
        self.assertFalse([c for c in fakes.calls if c[0] in (runner.SANDBOX_EXEC, runner.BWRAP)])

    def test_the_script_gets_the_helper_it_calls(self):
        rig = Here(self)
        git(rig.repo, "checkout", "-q", "main")
        base = commit(rig.repo, {"tools/test-temp.sh": "echo temp\n"}, "helper")
        head = commit(rig.repo, {"src.txt": "x\n"}, "head")
        rig.drop(base=base, head=head)
        rig.warm_cache(rig.locks())
        seen = []

        def process(argv, cwd, env, deadline):
            if argv[0] == "/bin/bash":
                seen.append((Path(argv[1]).parent / "test-temp.sh").read_text())
            return Fakes()(argv, cwd, env, deadline)

        rig.here(process)
        self.assertEqual(seen, ["echo temp\n"])

    def test_a_missing_cache_says_why_the_fetch_failed(self):
        rig = Here(self)
        rig.drop()
        (rig.root / "job-1/fetch.log").write_text("no such crate")
        content, _ = rig.here()
        self.assertEqual(content["steps"][0]["name"], "needs_network")
        self.assertIn("no such crate", (rig.root / "job-1/out/needs_network.log").read_text())


class BaseTests(unittest.TestCase):
    def check(self, process):
        rig = Here(self)
        rig.drop(manifest={"kinds": ["full"]})
        rig.warm_cache(rig.locks())
        content, _ = rig.here(process)
        return content["steps"][0]["result"], (rig.root / "job-1/out/full.log").read_text(), rig

    def test_a_test_that_also_fails_on_the_base_is_not_the_changes_fault(self):
        shell = Shell([("-p a --lib", "net::binds"), ("-p b --test all", "box")], on_base=("net::binds", "box"))
        result, log, _ = self.check(shell)
        self.assertEqual(result, "pass")
        self.assertIn("Also fails without this change:\nnet::binds\nbox", log)
        ran = [c for c in shell.calls if c[:2] == ["cargo", "test"]]
        self.assertEqual(ran[0], ["cargo", "test", "--offline", "--locked", "-p", "a", "--lib", "--",
                                  "--exact", "net::binds"])

    def test_the_failed_tests_run_on_the_base_commit(self):
        heads = []
        shell = Shell([("-p a --lib", "x")], on_base=("x",))

        def process(argv, cwd, env, deadline):
            if argv[:2] == ["cargo", "test"]:
                heads.append(git(cwd, "rev-parse", "HEAD"))
            return shell(argv, cwd, env, deadline)

        _, _, rig = self.check(process)
        self.assertEqual(heads, [rig.base])

    def test_a_test_that_passes_on_the_base_stays_the_changes_fault(self):
        result, log, _ = self.check(Shell([("-p a --lib", "old"), ("-p a --lib", "new")], on_base=("old",)))
        self.assertEqual(result, "fail")
        self.assertIn("Also fails without this change:\nold", log)
        self.assertNotIn("\nnew", log)

    def test_another_failed_step_stays_a_fail(self):
        result, _, _ = self.check(Shell([("-", "cargo-fmt"), ("-p a --lib", "old")], on_base=("old",)))
        self.assertEqual(result, "fail")

    def test_a_target_that_is_not_one_is_never_run(self):
        shell = Shell([("--config evil", "x"), ("-p a --lib", "--nocapture")], on_base=("x",))
        result, _, _ = self.check(shell)
        self.assertEqual(result, "fail")
        self.assertFalse([c for c in shell.calls if c[:2] == ["cargo", "test"]])

    def test_no_time_left_for_the_base_keeps_the_fail(self):
        shell = Shell([("-p a --lib", "x")], on_base=("x",))

        def process(argv, cwd, env, deadline):
            if argv[:2] == ["cargo", "test"]:
                raise runner.Deadline()
            return shell(argv, cwd, env, deadline)

        self.assertEqual(self.check(process)[0], "fail")


class FetchHereTests(unittest.TestCase):
    def rig(self):
        rig = Here(self)
        rig.drop()
        (rig.home / ".cargo/registry").mkdir(parents=True)
        return rig

    def test_the_lock_of_the_base_is_vendored_from_the_users_own_cache_first(self):
        rig = self.rig()
        ready, fakes = rig.fetch()
        vendor = [(c, e) for c, e in zip(fakes.calls, fakes.envs) if c[:2] == ["cargo", "vendor"]]
        self.assertEqual(len(vendor), 1)
        self.assertEqual(vendor[0][0][2:4], ["--offline", "--locked"])
        self.assertEqual(json.loads((ready / "locks.json").read_text()), rig.locks())
        self.assertFalse((ready / "cargo-home/registry").is_symlink())
        self.assertIn(str(ready), (ready / "cargo-home/config.toml").read_text())
        content, _ = rig.here()
        self.assertEqual(content["steps"][0]["result"], "pass")

    def test_a_crate_the_user_does_not_have_is_downloaded(self):
        rig = self.rig()
        fakes = Fakes()

        def process(argv, cwd, env, deadline):
            done = fakes(argv, cwd, env, deadline)
            return runner.Process(101, b"") if "--offline" in argv else done

        rig.fetch(process)
        vendor = [c for c in fakes.calls if c[:2] == ["cargo", "vendor"]]
        self.assertEqual(["--offline" in c for c in vendor], [True, False])

    def test_what_cargo_says_while_it_vendors_is_no_part_of_its_config(self):
        source = '[source.crates-io]\nreplace-with = "vendored-sources"\n'
        said = {
            f"   Vendoring a v1 (x) to y\nTo use vendored sources, add this:\n\n{source}": source,
            "There is no dependency to vendor in this project.\n": "",
        }
        for output, config in said.items():
            rig = self.rig()
            fakes = Fakes()

            def process(argv, cwd, env, deadline):
                if argv[:2] == ["cargo", "vendor"]:
                    return runner.Process(0, output.encode())
                return fakes(argv, cwd, env, deadline)

            ready, _ = rig.fetch(process)
            self.assertEqual((ready / "cargo-home/config.toml").read_text(), config)

    def test_a_failed_fetch_says_what_the_command_said(self):
        rig = self.rig()

        def process(argv, cwd, env, deadline):
            if argv[:2] == ["cargo", "vendor"]:
                return runner.Process(101, b"no route to the registry\n")
            return Fakes()(argv, cwd, env, deadline)

        with self.assertRaises(runner.Refused) as refused:
            rig.fetch(process)
        self.assertEqual(str(refused.exception), "prefetch_failed")
        self.assertIn(b"no route to the registry", refused.exception.output)
        self.assertIn(b"cargo vendor --locked ended with 101", refused.exception.output)

    def test_a_kept_lock_is_not_fetched_again(self):
        rig = self.rig()
        rig.warm_cache(rig.locks())
        _, fakes = rig.fetch()
        self.assertEqual(fakes.calls, [])

    def test_a_mac_without_cargo_deny_can_still_fetch(self):
        rig = self.rig()
        fakes = Fakes()

        def process(argv, cwd, env, deadline):
            if argv[:2] == ["cargo", "deny"]:
                return runner.Process(101, b"no such command")
            return fakes(argv, cwd, env, deadline)

        ready, _ = rig.fetch(process)
        self.assertTrue((ready / "locks.json").is_file())


class GitTests(unittest.TestCase):
    def test_git_is_the_real_one_and_not_the_one_that_warns_in_a_sandbox(self):
        rig = Here(self)
        real = rig.tmp / "tools/usr/bin/git"
        real.parent.mkdir(parents=True)
        real.write_text("")
        self.assertEqual(runner.own_git([rig.tmp / "none", rig.tmp / "tools"]), str(real))
        self.assertEqual(runner.own_git([rig.tmp / "none"]), runner.GIT)
        self.assertEqual(runner.git_args("status")[0], runner.GIT)


class ParentTests(unittest.TestCase):
    def test_the_whole_group_ends_when_the_daemon_is_gone(self):
        marker = f"notchling-here-{os.getpid()}"
        code = ("import signal, sys, time, check_runner as r\n"
                "signal.signal(signal.SIGTERM, r.on_stop)\n"
                "soon = time.monotonic() + 1\n"
                "r.follow(1, every=0.05, alive=lambda: time.monotonic() < soon)\n"
                "try:\n"
                f"    r.run_process([sys.executable, '-c', 'import time; time.sleep(30)  # {marker}'],"
                " None, {}, time.monotonic() + 20)\n"
                "except r.Stopped:\n"
                "    print('stopped')\n")
        done = subprocess.run([sys.executable, "-c", code], capture_output=True, text=True, timeout=15,
                              env={**os.environ, "PYTHONPATH": str(Path(runner.__file__).parent)})
        self.assertEqual(done.stdout.strip(), "stopped", done.stderr)
        listed = subprocess.run(["ps", "-axo", "command"], capture_output=True, text=True, timeout=10)
        self.assertNotIn(marker, listed.stdout)


class MainHereTests(unittest.TestCase):
    def run_main(self, user, uid):
        entry = SimpleNamespace(pw_name=user, pw_dir="home")
        out = io.StringIO()
        argv = ["--here", "folder", "--cache", "cache", "--build", "build", "--jobs", "2", "--home", "h",
                "--parent", "7"]
        with mock.patch.object(runner.pwd, "getpwuid", return_value=entry), \
                mock.patch.object(runner.os, "geteuid", return_value=uid), \
                mock.patch.object(runner, "follow") as follow, \
                mock.patch.object(runner.signal, "signal"), \
                mock.patch.object(runner, "run_here", return_value={"job": "j"}) as here, \
                redirect_stdout(out), redirect_stderr(io.StringIO()):
            return runner.main(argv), here, follow, out.getvalue()

    def test_a_check_here_prints_its_result_and_follows_the_daemon(self):
        code, here, follow, out = self.run_main("someone", 501)
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out), {"job": "j"})
        here.assert_called_once_with(Path("folder"), Path("cache"), Path("build"), 2, Path("h"))
        follow.assert_called_once_with(7)

    def test_root_and_the_runner_user_never_check_here(self):
        for user, uid in (("root", 0), ("notchling-agent", 502)):
            code, here, _, _ = self.run_main(user, uid)
            self.assertEqual(code, 1)
            here.assert_not_called()


if __name__ == "__main__":
    unittest.main()
