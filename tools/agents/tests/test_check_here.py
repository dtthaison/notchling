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

import check_here as here
import check_runner as runner
from .test_check_runner import Fakes, Rig, commit, git

RULES = "(version 1)\n(deny default)\n"
FULL = {"kinds": ["full"]}


def unboxed(argv):
    return argv[argv.index("-p") + 2:] if argv[0] == runner.SANDBOX_EXEC else argv


def grants(argv, tag):
    return [Path(a.split("=", 1)[1]) for a in argv if a.startswith(tag) and "=" in a and a[1:].split("=")[0].isdigit()]


def advise(ready):
    note = ready / "cargo-home/advisory-dbs/db-0/note"
    note.parent.mkdir(parents=True)
    note.write_text("old")
    (ready / here.ADVISED).touch()
    return ready / here.ADVISED


class Shell(Fakes):
    def __init__(self, failed=(), on_base=(), code=runner.ONLY_TESTS, rest=0, listed=None):
        super().__init__({"bash": code})
        self.failed = failed
        self.on_base = on_base
        self.rest = rest
        self.listed = listed
        self.boxes = []

    def __call__(self, argv, cwd, env, deadline):
        self.boxes.append(list(argv))
        argv = unboxed(argv)
        if argv[0] == "rustup":
            return runner.Process(0, here.WINDOWS.encode() + b"\n")
        if "--skip" in argv:
            super().__call__(argv, cwd, env, deadline)
            return runner.Process(self.rest, b"the rest\n")
        if "--list" in argv:
            names = self.listed if self.listed is not None else [n for _, n in self.failed]
            return runner.Process(0, "".join(f"{n}: test\n" for n in names).encode())
        done = super().__call__(argv, cwd, env, deadline)
        if argv[0] == "/bin/bash":
            Path(env["NOTCHLING_CHECK_FAILED"]).write_text("".join(f"{t}\t{n}\n" for t, n in self.failed))
        if argv[:2] == ["cargo", "test"] and "--exact" in argv:
            names = argv[argv.index("--exact") + 1:]
            lines = [f"test {n} ... {'FAILED' if n in self.on_base else 'ok'}" for n in names]
            failing = any(n in self.on_base for n in names)
            return runner.Process(101 if failing else 0, "\n".join(lines).encode())
        return done


class Here(Rig):
    def __init__(self, case, **more):
        super().__init__(case, **more)
        self.tmp = self.tmp.resolve()
        self.root, self.cache, self.home = (self.tmp / n for n in ("drop", "cache", "home"))
        self.box = self.tmp / "box.sb"
        self.box.write_text(RULES)
        for name in ("warm", "mark", "short"):
            (self.tmp / name).mkdir()
        self.options = SimpleNamespace(cache=self.cache, warm=self.tmp / "warm", home=self.home, jobs=3,
                                       box=self.box, mark=self.tmp / "mark", short=self.tmp / "short",
                                       known=self.tmp / "known")

    def has_deny(self):
        tool = self.home / ".cargo/bin/cargo-deny"
        tool.parent.mkdir(parents=True)
        tool.write_text("")
        tool.chmod(0o755)

    def here(self, process=None, job="job-1"):
        process = process or Shell(code=0)
        return here.check_here(self.root / job, self.options, process), process

    def warm(self, process=None, job="job-1"):
        process = process or Shell()
        return here.warm_here(self.root / job, self.options, process), process

    def fetch(self, process=None, job="job-1"):
        process = process or Fakes()
        return here.fetch_here(self.root / job, self.cache, self.home, process), process

    def ready(self, manifest=FULL):
        self.drop(manifest=manifest)
        advise(self.warm_cache(self.locks()))
        return self


class RunHereTests(unittest.TestCase):
    def test_a_check_has_a_room_of_its_own_and_half_the_cores(self):
        rig = Here(self).ready()
        content, fakes = rig.here()
        self.assertEqual([(s["name"], s["result"]) for s in content["steps"]], [("full", "pass")])
        env = fakes.envs[[c[0] for c in fakes.calls].index("/bin/bash")]
        room = Path(env["HOME"]).parent
        self.assertEqual((room.parent.name, room.parent.parent.parent), ("rooms", rig.root / "job-1"))
        for name, part in (("CARGO_TARGET_DIR", "target"), ("CARGO_HOME", "cargo")):
            self.assertEqual(env[name], str(room / part))
        self.assertEqual(env["TMPDIR"], str(rig.options.short / "0"))
        self.assertEqual(env["RUSTUP_HOME"], str(rig.home / ".rustup"))
        self.assertIn(str(rig.home / ".cargo/bin"), env["PATH"].split(":")[:2])
        self.assertEqual((env["CARGO_BUILD_JOBS"], env["RUST_TEST_THREADS"]), ("3", "3"))
        self.assertTrue((rig.root / "job-1/out/full.log").is_file())

    def test_every_command_runs_in_a_box_and_none_may_write_what_the_runner_reads(self):
        rig = Here(self).ready()
        _, fakes = rig.here(Shell([("-p a --lib", "x")], on_base=("x",)))
        self.assertTrue(all(argv[0] == runner.SANDBOX_EXEC for argv in fakes.boxes))
        for argv in fakes.boxes:
            for path in grants(argv, "W"):
                own = path.name == "own" or path.parent == rig.options.short
                self.assertTrue(own or path.parent.parent.name == "rooms", path)
        shell = next(argv for argv in fakes.boxes if unboxed(argv)[0] == "/bin/bash")
        scripts = Path(unboxed(shell)[1]).parent
        self.assertIn(scripts, grants(shell, "R"))
        self.assertFalse([path for path in grants(shell, "W") if path in (scripts, *scripts.parents)])

    def test_the_base_never_shares_a_folder_with_the_change(self):
        rig = Here(self).ready()
        _, fakes = rig.here(Shell([("-p a --lib", "x")], on_base=("x",)))
        change = next(argv for argv in fakes.boxes if unboxed(argv)[0] == "/bin/bash")
        base = next(argv for argv in fakes.boxes if unboxed(argv)[:2] == ["cargo", "test"])
        self.assertFalse(set(grants(change, "W")) & set(grants(base, "W")))

    def test_a_repro_runs_each_commit_in_a_room_of_its_own(self):
        rig = Here(self)
        test = {"kind": "cargo", "package": "p", "filter": "a::b"}
        rig.ready({"kinds": ["repro_branch"], "test": test})
        _, fakes = rig.here()
        ran = next(argv for argv in fakes.boxes if unboxed(argv)[0] == "cargo")
        self.assertIn("(deny default)", ran[ran.index("-p") + 1])

    def test_the_script_gets_the_helper_it_calls(self):
        rig = Here(self)
        git(rig.repo, "checkout", "-q", "main")
        base = commit(rig.repo, {"tools/test-temp.sh": "echo temp\n"}, "helper")
        head = commit(rig.repo, {"src.txt": "x\n"}, "head")
        rig.drop(base=base, head=head)
        rig.warm_cache(rig.locks())
        seen = []
        shell = Shell(code=0)

        def process(argv, cwd, env, deadline):
            inner = unboxed(argv)
            if inner[0] == "/bin/bash":
                seen.append((Path(inner[1]).parent / "test-temp.sh").read_text())
            return shell(argv, cwd, env, deadline)

        rig.here(process)
        self.assertEqual(seen, ["echo temp\n"])

    def test_a_missing_cache_says_why_the_fetch_failed(self):
        rig = Here(self)
        rig.drop()
        (rig.root / "job-1/fetch.log").write_text("no such crate")
        content, _ = rig.here()
        self.assertEqual(content["steps"][0]["name"], "needs_network")
        self.assertIn("no such crate", (rig.root / "job-1/out/needs_network.log").read_text())

    def test_the_time_of_a_check_starts_when_its_room_is_ready(self):
        rig = Here(self).ready({"kinds": ["full"], "timeoutS": 60})
        left = {}
        shell = Shell(code=0)

        def process(argv, cwd, env, deadline):
            left.setdefault(Path(unboxed(argv)[0]).name, deadline)
            return shell(argv, cwd, env, deadline)

        with mock.patch.object(here.time, "monotonic", return_value=1000.0):
            rig.here(process)
        self.assertEqual(left["git"], 1000.0 + here.STAGE_S)
        self.assertEqual(left["bash"], 1060.0)

    def test_a_mac_without_cargo_deny_says_so(self):
        for there, missing, wanted in ((False, ["cargo-deny"], "0"), (True, None, None)):
            rig = Here(self).ready()
            if there:
                rig.has_deny()
            with mock.patch.object(here, "PREFIXES", ()):
                content, fakes = rig.here()
            env = fakes.envs[[c[0] for c in fakes.calls].index("/bin/bash")]
            self.assertEqual(content["steps"][0].get("missing"), missing)
            self.assertEqual(env.get("NOTCHLING_CHECK_DENY"), wanted)


class BaseTests(unittest.TestCase):
    def check(self, process):
        rig = Here(self).ready()
        content, _ = rig.here(process)
        return content["steps"][0], (rig.root / "job-1/out/full.log").read_text(), rig

    def test_a_test_that_also_fails_on_the_base_is_excused_by_name(self):
        shell = Shell([("-p a --lib", "net::binds"), ("-p b --test all", "box")], on_base=("net::binds", "box"))
        step, log, _ = self.check(shell)
        self.assertEqual((step["result"], step["excused"]), ("pass", ["net::binds", "box"]))
        self.assertIn("Also fails without this change:\nnet::binds\nbox", log)
        ran = [c for c in shell.calls if c[:2] == ["cargo", "test"]]
        self.assertEqual(ran[0], ["cargo", "test", "--offline", "--locked", "-p", "a", "--lib", "--",
                                  "--exact", "net::binds"])
        self.assertEqual(ran[-1][4:], ["--workspace", "--no-fail-fast", "--", "--exact", "--skip", "box",
                                       "--skip", "net::binds"])

    def test_a_list_that_hides_another_failure_excuses_nothing(self):
        step, log, _ = self.check(Shell([("-p a --lib", "old")], on_base=("old",), rest=101))
        self.assertEqual(step["result"], "fail")
        self.assertNotIn("excused", step)
        self.assertIn("The other tests did not pass on their own", log)

    def test_a_list_never_helps_when_something_else_failed(self):
        shell = Shell([("-p a --lib", "old")], on_base=("old",), code=1)
        step, _, _ = self.check(shell)
        self.assertEqual(step["result"], "fail")
        self.assertFalse([c for c in shell.calls if c[:2] == ["cargo", "test"]])

    def test_a_name_that_two_tests_have_is_not_excused(self):
        step, log, _ = self.check(Shell([("-p a --lib", "old")], on_base=("old",), listed=["old", "old"]))
        self.assertEqual(step["result"], "fail")
        self.assertIn("old is the name of more than one test", log)

    def test_the_failed_tests_run_on_the_base_commit(self):
        heads = []
        shell = Shell([("-p a --lib", "x")], on_base=("x",))

        def process(argv, cwd, env, deadline):
            inner = unboxed(argv)
            if inner[:2] == ["cargo", "test"] and "--workspace" not in inner:
                heads.append(git(cwd, "rev-parse", "HEAD"))
            return shell(argv, cwd, env, deadline)

        _, _, rig = self.check(process)
        self.assertEqual(heads, [rig.base])

    def test_a_test_that_passes_on_the_base_stays_the_changes_fault(self):
        step, log, _ = self.check(Shell([("-p a --lib", "old"), ("-p a --lib", "new")], on_base=("old",)))
        self.assertEqual(step["result"], "fail")
        self.assertIn("Also fails without this change:\nold", log)
        self.assertNotIn("\nnew", log)

    def test_a_list_too_long_for_a_pull_request_excuses_nothing(self):
        names = ["t" * 200 + str(n) for n in range(1000)]
        shell = Shell([("-p a --lib", name) for name in names], on_base=names)
        step, _, _ = self.check(shell)
        self.assertEqual(step["result"], "fail")
        self.assertFalse([c for c in shell.calls if c[:2] == ["cargo", "test"]])

    def test_a_target_that_is_not_one_is_never_run(self):
        shell = Shell([("--config evil", "x"), ("-p a --lib", "--nocapture")], on_base=("x",))
        step, _, _ = self.check(shell)
        self.assertEqual(step["result"], "fail")
        self.assertFalse([c for c in shell.calls if c[:2] == ["cargo", "test"]])

    def test_a_list_that_is_a_link_is_not_read(self):
        rig = Here(self).ready()
        away = rig.tmp / "away"
        away.write_text("-p a --lib\tx\n")
        shell = Shell([("-p a --lib", "x")], on_base=("x",))

        def process(argv, cwd, env, deadline):
            done = shell(argv, cwd, env, deadline)
            if unboxed(argv)[0] == "/bin/bash":
                listed = Path(env["NOTCHLING_CHECK_FAILED"])
                listed.unlink()
                listed.symlink_to(away)
            return done

        content, _ = rig.here(process)
        self.assertEqual(content["steps"][0]["result"], "fail")

    def test_no_time_left_for_the_base_is_a_timeout(self):
        shell = Shell([("-p a --lib", "x")], on_base=("x",))

        def process(argv, cwd, env, deadline):
            if unboxed(argv)[:2] == ["cargo", "test"]:
                raise runner.Deadline()
            return shell(argv, cwd, env, deadline)

        step, log, _ = self.check(process)
        self.assertEqual(step["result"], "timeout")
        self.assertIn("checks ran", log)


class WarmTests(unittest.TestCase):
    def test_the_base_is_built_once_and_every_attempt_gets_a_copy(self):
        rig = Here(self).ready()

        def process(argv, cwd, env, deadline):
            if unboxed(argv)[:3] == ["cargo", "test", "--offline"] and "--no-run" in argv:
                Path(env["CARGO_TARGET_DIR"], "built").write_text("base")
            return shell(argv, cwd, env, deadline)

        shell = Shell(code=0)
        made, _ = rig.warm(process)
        self.assertTrue(made["made"])
        self.assertEqual(os.listdir(rig.options.warm), [made["warm"]])
        kept = rig.options.warm / made["warm"]
        self.assertEqual(sorted(os.listdir(kept)), ["made.json", "repo", "target"])
        again, _ = rig.warm(process)
        self.assertEqual(again, {"warm": made["warm"], "made": False})
        seen = []

        def check(argv, cwd, env, deadline):
            if unboxed(argv)[0] == "/bin/bash":
                built = Path(env["CARGO_TARGET_DIR"], "built")
                seen.append((built.read_text(), git(cwd, "rev-parse", "HEAD"), (Path(cwd) / "src.txt").exists()))
                built.write_text("changed")
            return shell(argv, cwd, env, deadline)

        rig.here(check)
        self.assertEqual(seen, [("base", rig.head, True)])
        self.assertEqual((kept / "target/built").read_text(), "base")

    def test_a_file_the_change_left_alone_keeps_its_time(self):
        rig = Here(self).ready()
        made, _ = rig.warm()
        kept = rig.options.warm / made["warm"] / "repo/tools/check.sh"
        os.utime(kept, (1000, 1000))
        seen = []
        shell = Shell(code=0)

        def process(argv, cwd, env, deadline):
            if unboxed(argv)[0] == "/bin/bash":
                seen.append([(Path(cwd) / n).stat().st_mtime for n in ("tools/check.sh", "src.txt")])
            return shell(argv, cwd, env, deadline)

        rig.here(process)
        self.assertEqual(seen[0][0], 1000)
        self.assertGreater(seen[0][1], 1000)

    def test_a_base_that_does_not_build_leaves_nothing(self):
        rig = Here(self).ready()
        with self.assertRaises(runner.Refused) as refused:
            rig.warm(Fake101())
        self.assertEqual(str(refused.exception), "base_unbuilt")
        self.assertFalse([n for n in os.listdir(rig.options.warm) if not n.startswith(".")])

    def test_what_was_built_with_the_old_place_in_it_is_built_again(self):
        rig = Here(self)
        target = rig.tmp / "target"
        old = rig.tmp / "old"
        files = {
            "debug/build/a/1/out/a-1.d": f"x: y\n# env-dep:CARGO_MANIFEST_DIR={old}/repo/a\n",
            "debug/build/b/2/out/b-2.d": "x: y\n# env-dep:HOME=z\n",
            "debug/build/c/3/run/stdout": f"cargo:rustc-env=AT={old}/repo/c\n",
            "debug/build/d/4/run/stdout": f"cargo:rustc-link-search={old}/target/d\n",
        }
        for name, text in files.items():
            path = target / name
            path.parent.mkdir(parents=True)
            path.write_text(text)
            (path.parent.parent / "fingerprint").mkdir()
        classic = {
            "release/deps/e-5.d": f"x: y\n# env-dep:OUT_DIR={old}/target/e\n",
            "release/build/f-6/output": f"cargo:rustc-env=AT={old}/repo/f\n",
        }
        for name, text in classic.items():
            path = target / name
            path.parent.mkdir(parents=True)
            path.write_text(text)
        for name in ("e-5", "f-6", "g-7"):
            (target / "release/.fingerprint" / name).mkdir(parents=True)
        here.forget_old_place(target, str(old))
        self.assertEqual(sorted(str(p.relative_to(target)) for p in target.rglob("fingerprint")),
                         ["debug/build/b/2/fingerprint", "debug/build/d/4/fingerprint"])
        self.assertEqual(os.listdir(target / "release/.fingerprint"), ["g-7"])


class Fake101(Shell):
    def __call__(self, argv, cwd, env, deadline):
        done = super().__call__(argv, cwd, env, deadline)
        return runner.Process(101, b"broken\n") if "--no-run" in argv else done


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
        advise(rig.warm_cache(rig.locks()))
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

    def test_the_developer_folder_is_the_one_the_user_chose_when_it_is_a_known_one(self):
        rig = Here(self)
        one, two = str(rig.tmp / "one"), str(rig.tmp / "two")
        for folder in (one, two):
            git_file = Path(folder) / "usr/bin/git"
            git_file.parent.mkdir(parents=True)
            git_file.write_text("")
        link = rig.tmp / "link"
        link.symlink_to(two)
        self.assertEqual(here.developer_folder(link, (one, two)), two)
        self.assertEqual(here.developer_folder(link, (one,)), one)
        self.assertEqual(here.developer_folder(rig.tmp / "none", (one, two)), one)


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
        try:
            listed = subprocess.run(["ps", "-axo", "command"], capture_output=True, text=True, timeout=10)
        except PermissionError:
            self.skipTest("the running programs can't be listed here")
        self.assertNotIn(marker, listed.stdout)


class MainHereTests(unittest.TestCase):
    def run_main(self, user, uid, step="check", error=None):
        entry = SimpleNamespace(pw_name=user, pw_dir="home")
        out = io.StringIO()
        argv = [step, "--job", "folder", "--cache", "cache", "--warm", "warm", "--jobs", "2", "--home", "h",
                "--parent", "7", "--box", "b", "--mark", "m", "--short", "s", "--known", "k"]
        with mock.patch.object(here.pwd, "getpwuid", return_value=entry), \
                mock.patch.object(here.os, "geteuid", return_value=uid), \
                mock.patch.object(runner, "follow") as follow, \
                mock.patch.object(here.signal, "signal"), \
                mock.patch.object(here, "check_here", return_value={"job": "j"}, side_effect=error) as ran, \
                redirect_stdout(out), redirect_stderr(io.StringIO()):
            return here.main(argv), ran, follow, out.getvalue()

    def test_a_check_here_prints_its_result_and_follows_the_daemon(self):
        code, ran, follow, out = self.run_main("someone", 501)
        self.assertEqual(code, 0)
        self.assertEqual(json.loads(out), {"job": "j"})
        self.assertEqual(ran.call_args.args[0], Path("folder"))
        self.assertEqual(ran.call_args.args[1].jobs, 2)
        follow.assert_called_once_with(7)

    def test_out_of_time_has_an_exit_code_of_its_own(self):
        self.assertEqual(self.run_main("someone", 501, error=runner.Deadline())[0], 3)
        self.assertEqual(self.run_main("someone", 501, error=runner.Refused("x"))[0], 1)

    def test_root_and_the_runner_user_never_check_here(self):
        for user, uid in (("root", 0), ("notchling-agent", 502)):
            code, ran, _, _ = self.run_main(user, uid)
            self.assertEqual(code, 1)
            ran.assert_not_called()
