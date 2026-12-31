from __future__ import annotations

import errno
import json
import os
import resource
import sys
import tempfile
import time
import unittest
from contextlib import nullcontext
from pathlib import Path
from unittest import mock

import check_runner as runner
from .test_check_runner import Fakes, Rig, git

PLAIN = {"PATH": "/bin:/usr/bin"}
DETACHES = """import os, sys
if os.fork():
    os._exit(0)
os.setsid()
print('detached', flush=True)
open(sys.argv[1]).read()
"""
SHOWS = """import json, resource as r
print(json.dumps([r.getrlimit(k)[1] for k in (r.RLIMIT_FSIZE, r.RLIMIT_NOFILE, r.RLIMIT_NPROC)]))
"""


class Failing(Fakes):
    def __init__(self, failed, on_base, rest=0, shown=True):
        super().__init__({"bash": runner.ONLY_TESTS})
        self.failed, self.on_base, self.rest, self.shown = failed, on_base, rest, shown
        self.heads = []

    def note(self, listed):
        text = "".join(f"{target}\t{name}\n" for target, name in self.failed)
        if self.shown is None:
            away = listed.parent / "away"
            away.write_text(text)
            listed.symlink_to(away)
        else:
            listed.write_text(text if self.shown else "")

    def __call__(self, argv, cwd, env, deadline):
        done = super().__call__(argv, cwd, env, deadline)
        if argv[0] == "/bin/bash":
            self.note(Path(env["NOTCHLING_CHECK_FAILED"]))
        if argv[:2] != ["cargo", "test"]:
            return done
        kind = "rest" if "--skip" in argv else "list" if "--list" in argv else "base"
        self.heads.append((kind, git(cwd, "rev-parse", "HEAD")))
        if kind == "rest":
            return runner.Process(self.rest, b"the rest\n")
        if kind == "list":
            return runner.Process(0, "".join(f"{name}: test\n" for _, name in self.failed).encode())
        names = argv[argv.index("--exact") + 1:]
        failing = [name for name in names if name in self.on_base]
        lines = "".join(f"test {name} ... {'FAILED' if name in failing else 'ok'}\n" for name in names)
        return runner.Process(101 if failing else 0, lines.encode())


class ExcusedTests(unittest.TestCase):
    def check(self, failed, on_base, **more):
        rig = Rig(self)
        rig.drop(manifest={"kinds": ["full"]})
        rig.warm_cache(rig.locks())
        fakes = Failing(failed, on_base, **more)
        result, _ = rig.run(process=fakes)
        return result["steps"][0], (rig.root / "job-1/out/full.log").read_text(), fakes, rig

    def test_a_machine_names_the_tests_it_excused(self):
        step, log, fakes, _ = self.check([("-p a --lib", "net::binds")], ("net::binds",))
        self.assertEqual((step["result"], step.get("excused")), ("pass", ["net::binds"]))
        self.assertIn("Also fails without this change:\nnet::binds", log)
        rest = next(call for call in fakes.calls if "--skip" in call)
        self.assertEqual(rest[-2:], ["--skip", "net::binds"])

    def test_a_list_that_hides_another_failure_excuses_nothing_on_a_machine(self):
        step, log, _, _ = self.check([("-p a --lib", "old")], ("old",), rest=101)
        self.assertEqual(step["result"], "fail")
        self.assertNotIn("excused", step)
        self.assertIn("The other tests did not pass on their own", log)

    def test_the_rest_runs_on_the_change_and_the_failed_tests_on_the_base(self):
        _, _, fakes, rig = self.check([("-p a --lib", "old")], ("old",))
        self.assertEqual(fakes.heads, [("base", rig.base), ("list", rig.head), ("rest", rig.head)])

    def test_a_list_that_is_empty_or_a_link_excuses_nothing(self):
        for shown in (False, None):
            step, _, fakes, _ = self.check([("-p a --lib", "old")], ("old",), shown=shown)
            self.assertEqual(step["result"], "fail")
            self.assertFalse([call for call in fakes.calls if call[:2] == ["cargo", "test"]])


class TroubleTests(unittest.TestCase):
    def broken(self, error):
        rig = Rig(self)
        rig.drop(manifest={"kinds": ["full"]})
        rig.warm_cache(rig.locks())

        def process(argv, cwd, env, deadline):
            if argv[0] == "/bin/bash":
                raise error
            return Fakes()(argv, cwd, env, deadline)

        result, _ = rig.run(process=process)
        step = result["steps"][0]
        return step["name"], (rig.root / "job-1/out" / step["log"]).read_text()

    def test_a_full_disk_has_a_name_of_its_own(self):
        self.assertEqual(self.broken(OSError(errno.ENOSPC, "No space left on device"))[0], "disk_full")
        self.assertEqual(self.broken(runner.Refused("disk_full", b"half a build")), ("disk_full", "half a build"))

    def test_the_runners_own_trouble_says_what_happened(self):
        name, log = self.broken(PermissionError(errno.EPERM, "Operation not permitted"))
        self.assertEqual(name, "runner_error")
        self.assertIn("Operation not permitted", log)


class EndTests(unittest.TestCase):
    def test_the_number_of_a_child_that_was_waited_for_is_never_signalled(self):
        for code, ended in ((None, [mock.call(4_000_000, runner.signal.SIGKILL)]), (0, []), (-9, [])):
            child = mock.Mock(pid=4_000_000, returncode=code)
            with mock.patch.object(runner.os, "killpg") as killed:
                runner.end_group(child)
            self.assertEqual(killed.call_args_list, ended)

    def test_a_group_that_is_gone_already_is_still_a_timeout(self):
        with tempfile.TemporaryDirectory() as tmp:
            wait = Path(tmp) / "wait"
            os.mkfifo(wait)
            for refusal in (None, PermissionError(errno.EPERM, "not permitted"), ProcessLookupError()):
                killed = mock.patch.object(runner.os, "killpg", side_effect=refusal) if refusal else nullcontext()
                try:
                    with killed, self.assertRaises(runner.Deadline) as late:
                        runner.run_process([sys.executable, "-c", DETACHES, str(wait)], tmp, dict(os.environ),
                                           time.monotonic() + 1.0)
                finally:
                    with open(wait, "w"):
                        pass
                self.assertEqual(late.exception.output, b"detached\n")

    def test_what_the_watch_finds_ends_the_whole_group_and_keeps_the_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            pidfile = Path(tmp) / "pid"
            looks = []

            def watch():
                looks.append(1)
                return "disk_full" if pidfile.is_file() and len(looks) > 2 else None

            script = f"echo writing; echo $$ > {pidfile}; exec /bin/sleep 60"
            with self.assertRaises(runner.Refused) as full:
                runner.run_process(["/bin/sh", "-c", script], tmp, PLAIN, time.monotonic() + 20,
                                   watch=watch, every=0.05)
            self.assertEqual((str(full.exception), full.exception.output), ("disk_full", b"writing\n"))
            with self.assertRaises(ProcessLookupError):
                os.kill(int(pidfile.read_text()), 0)

    def test_a_program_that_never_stops_talking_is_watched_too(self):
        with tempfile.TemporaryDirectory() as tmp:
            looks = []

            def watch():
                looks.append(1)
                return "disk_full" if len(looks) > 2 else None

            with self.assertRaises(runner.Refused):
                runner.run_process(["/usr/bin/yes"], tmp, PLAIN, time.monotonic() + 20, watch=watch, every=0.05)


class LimitTests(unittest.TestCase):
    def test_the_limits_hold_for_the_program_and_not_for_the_runner(self):
        kinds = (resource.RLIMIT_FSIZE, resource.RLIMIT_NOFILE, resource.RLIMIT_NPROC)
        before = [resource.getrlimit(kind) for kind in kinds]
        own = runner.own_processes() or 4096
        with tempfile.TemporaryDirectory() as tmp:
            done = runner.run_process([sys.executable, "-c", SHOWS], tmp, dict(os.environ), time.monotonic() + 20,
                                      limits=runner.limits_for(own))
        wanted = [runner.MOST_FILE_BYTES, runner.MOST_OPEN, own + runner.MORE_PROCESSES]
        most = [hard for _, hard in before]
        self.assertEqual(json.loads(done.output),
                         [min(want, hard) if hard >= 0 else want for want, hard in zip(wanted, most)])
        self.assertEqual(before, [resource.getrlimit(kind) for kind in kinds])

    def test_a_file_over_the_limit_is_cut(self):
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(runner, "MOST_FILE_BYTES", 65536):
            done = runner.run_process(["/bin/sh", "-c", "head -c 200000 /dev/zero > big"], tmp, PLAIN,
                                      time.monotonic() + 20, limits=runner.limits_for(runner.own_processes()))
            self.assertNotEqual(done.code, 0)
            self.assertEqual((Path(tmp) / "big").stat().st_size, 65536)

    @unittest.skipUnless(sys.platform == "darwin", "the kernel is asked only on macOS")
    def test_the_processes_of_this_user_are_only_counted(self):
        self.assertGreater(runner.own_processes(), 1)


if __name__ == "__main__":
    unittest.main()
