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

import check_here as here
import check_runner as runner
from .programs import Asked
from .test_check_runner import Fakes, Rig

PLAIN = {"PATH": "/bin:/usr/bin"}
DETACHES = """import os, sys
near, far = os.pipe()
if os.fork():
    os.read(near, 1)
    os._exit(0)
os.setsid()
print('detached', flush=True)
os.write(far, b'x')
open(sys.argv[1]).read()
"""
SHOWS = """import json, resource as r
print(json.dumps([r.getrlimit(k)[1] for k in (r.RLIMIT_FSIZE, r.RLIMIT_NOFILE, r.RLIMIT_NPROC)]))
"""


class Failing(Fakes):
    def __init__(self, failed, on_base, listed=True):
        super().__init__(dict(bash=runner.ONLY_TESTS))
        self.again, self.listed = Asked(failed, on_base), listed

    def note(self, cwd, env):
        self.again.note(cwd, env)
        listed = Path(env["NOTCHLING_CHECK_FAILED"])
        if self.listed is None:
            away = listed.rename(listed.parent / "away")
            listed.symlink_to(away)
        elif not self.listed:
            listed.write_text("")

    def __call__(self, argv, cwd, env, deadline):
        done = super().__call__(argv, cwd, env, deadline)
        if argv[0] == "/bin/bash":
            self.note(cwd, env)
        return self.again.run(argv, cwd) if argv[:2] == ["cargo", "test"] else done


class ExcusedTests(unittest.TestCase):
    def check(self, failed, on_base, **more):
        rig = Rig(self)
        rig.drop(manifest=dict(kinds=["full"]))
        rig.warm_cache(rig.locks())
        fakes = Failing(failed, on_base, **more)
        result, _ = rig.run(process=fakes)
        return result["steps"][0], (rig.root / "job-1/out/full.log").read_text(), fakes

    def test_a_machine_names_the_tests_it_excused(self):
        step, log, fakes = self.check([("-p a --lib", "net::binds")], ("net::binds",))
        self.assertEqual((step["result"], step.get("excused")), ("pass", ["net::binds"]))
        self.assertTrue(log.endswith("Also fails without this change:\nnet::binds\n"), log)
        self.assertEqual(fakes.again.runs, [(place, ["net::binds"]) for place in ("change", "change", "base", "base")])

    def test_a_list_that_is_empty_or_a_link_excuses_nothing(self):
        for listed in (False, None):
            step, log, fakes = self.check([("-p a --lib", "old")], ("old",), listed=listed)
            self.assertEqual(step["result"], "fail")
            self.assertEqual(fakes.again.runs, [])
            self.assertTrue(log.endswith(f"{runner.NO_LIST}\n"), log)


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

    def test_a_program_that_left_the_group_never_keeps_its_leader_waiting(self):
        with tempfile.TemporaryDirectory() as tmp:
            wait = Path(tmp) / "wait"
            os.mkfifo(wait)
            for refusal in (None, PermissionError(errno.EPERM, "not permitted"), ProcessLookupError()):
                killed = mock.patch.object(runner.os, "killpg", side_effect=refusal) if refusal else nullcontext()
                try:
                    with killed:
                        done = runner.run_process([sys.executable, "-c", DETACHES, str(wait)], tmp, dict(os.environ),
                                                  time.monotonic() + 20)
                finally:
                    with open(wait, "w"):
                        pass
                self.assertEqual((done.code, done.output), (0, b"detached\n"))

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
        own = here.own_processes() or range(4096)
        with tempfile.TemporaryDirectory() as tmp:
            done = runner.run_process([sys.executable, "-c", SHOWS], tmp, dict(os.environ), time.monotonic() + 20,
                                      limits=here.limits_for(own))
        wanted = [here.MOST_FILE_BYTES, here.MOST_OPEN, len(own) + here.MORE_PROCESSES]
        most = [hard for _, hard in before]
        self.assertEqual(json.loads(done.output),
                         [min(want, hard) if hard >= 0 else want for want, hard in zip(wanted, most)])
        self.assertEqual(before, [resource.getrlimit(kind) for kind in kinds])

    def test_a_file_over_the_limit_is_cut(self):
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(here, "MOST_FILE_BYTES", 65536):
            done = runner.run_process(["/bin/sh", "-c", "head -c 200000 /dev/zero > big"], tmp, PLAIN,
                                      time.monotonic() + 20, limits=here.limits_for(here.own_processes()))
            self.assertNotEqual(done.code, 0)
            self.assertEqual((Path(tmp) / "big").stat().st_size, 65536)

    @unittest.skipUnless(sys.platform == "darwin", "the kernel is asked only on macOS")
    def test_the_processes_of_this_user_are_only_listed(self):
        self.assertIn(os.getpid(), here.own_processes())


if __name__ == "__main__":
    unittest.main()
