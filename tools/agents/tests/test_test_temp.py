from __future__ import annotations

import json
import os
import select
import shutil
import signal
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

TOOLS = Path(__file__).resolve().parents[2]
SCRIPT = TOOLS / "test-temp.sh"
RUNNER = TOOLS / "test-run.pl"
MINE = str(os.getpid())
TEST_NAME = "probe-0123456789abcdef"
PROGRAM = """#!/usr/bin/env python3
import json, os, select, signal, sys
signal.signal(signal.SIGINT, signal.SIG_DFL)
what, temp = sys.argv[1], os.environ.get("TMPDIR", "")
os.makedirs(os.path.join(temp, "nl-left"), exist_ok=True)


def said(name, frame):
    os.write(1, (signal.Signals(name).name + "\\n").encode())
    os._exit(7)


if what == "report":
    print(json.dumps({"tmp": temp, "pid": os.getpid(), "args": sys.argv[2:], "stdin": sys.stdin.read()}))
    sys.exit(int(os.environ.get("PROBE_CODE", "0")))
if what == "die":
    signal.signal(signal.SIGFPE, signal.SIG_DFL)
    os.kill(os.getpid(), int(sys.argv[2]))
if what == "catch":
    for number in (signal.SIGHUP, signal.SIGINT, signal.SIGTERM, signal.SIGALRM):
        signal.signal(number, said)
print("ready", os.getpid(), temp, sep="\\t", flush=True)
select.select([sys.stdin], [], [], 30)
"""


def ended():
    process = subprocess.Popen(["true"], stdin=subprocess.DEVNULL)
    process.wait(timeout=30)
    return str(process.pid)


def made(root, name, mark=True):
    folder = root / name
    folder.mkdir(parents=True)
    (folder / "file").write_text("x")
    if mark:
        (root / f"{name}.mine").write_text("")
    return folder


class TestTempTests(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.base = Path(held.name)
        self.root = self.base / f"nlt-{os.getuid()}"

    def run_script(self, *args, **env):
        base = {k: v for k, v in os.environ.items() if k != "NEXTEST_ENV"}
        base.update(TMPDIR=str(self.base), NOTCHLING_TEST_TEMP=str(self.base))
        result = subprocess.run(["sh", str(SCRIPT), *args], capture_output=True, text=True, timeout=30,
                                stdin=subprocess.DEVNULL, cwd=self.base, env={**base, **env})
        self.assertEqual((result.returncode, result.stderr), (0, ""))
        return result.stdout.strip()

    def running(self):
        process = subprocess.Popen(["sleep", "60"], stdin=subprocess.DEVNULL)
        self.addCleanup(process.wait, 30)
        self.addCleanup(process.kill)
        return str(process.pid)

    def left(self):
        return {p.name for p in self.root.iterdir()}

    def test_a_run_gets_a_folder_only_its_owner_can_open(self):
        folder = Path(self.run_script(MINE))
        self.assertEqual(folder, self.root / MINE)
        self.assertEqual(folder.stat().st_mode & 0o777, 0o700)
        self.assertEqual(self.root.stat().st_mode & 0o777, 0o700)
        self.assertEqual(self.left(), {MINE, f"{MINE}.mine"})

    def test_nextest_is_told_through_its_file(self):
        told = self.base / "env"
        self.assertEqual(self.run_script(NEXTEST_ENV=str(told)), "")
        self.assertEqual(told.read_text(), f"TMPDIR={self.root / MINE}\n")

    def test_only_folders_of_runs_that_ended_are_removed(self):
        gone, runs, not_ours, unmarked = ended(), self.running(), "1", ended()
        for name in (gone, runs, not_ours, "notes", "12ab"):
            made(self.root, name)
        made(self.root, unmarked, mark=False)
        self.run_script(MINE)
        kept = {n for name in (runs, not_ours, "notes", "12ab") for n in (name, f"{name}.mine")}
        self.assertEqual(self.left(), kept | {unmarked, MINE, f"{MINE}.mine"})
        self.assertTrue((self.root / runs / "file").exists())

    def test_no_link_is_ever_followed(self):
        elsewhere = self.base / "elsewhere"
        linked, fake_mark = ended(), ended()
        made(elsewhere, "kept", mark=False)
        made(self.root, fake_mark, mark=False)
        (self.root / linked).symlink_to(elsewhere / "kept")
        (self.root / f"{linked}.mine").write_text("")
        (self.root / f"{fake_mark}.mine").symlink_to(elsewhere / "kept/file")
        self.run_script(MINE)
        self.run_script("--remove", str(self.root / linked))
        self.run_script("--remove", str(self.root / fake_mark))
        self.assertEqual((elsewhere / "kept/file").read_text(), "x")
        self.assertTrue((self.root / linked).is_symlink())
        self.assertTrue((self.root / fake_mark / "file").exists())

    def test_asked_to_remove_it_takes_only_a_folder_it_made(self):
        marked, plain = made(self.root, MINE), made(self.root, "77", mark=False)
        outside = made(self.base / "other", MINE)
        usual, strange = made(self.base, "nlt.abc123"), made(self.base, "nl-abc123")
        unmarked = made(self.base, "nlt.def456", mark=False)
        for folder in (marked, plain, outside, usual, strange, unmarked, self.root, f"{self.root}/x/../{MINE}", ""):
            self.run_script("--remove", str(folder))
        for gone in (marked, usual):
            self.assertEqual((gone.exists(), Path(f"{gone}.mine").exists()), (False, False), gone)
        for kept in (plain, outside, strange, unmarked):
            self.assertTrue((kept / "file").exists(), kept)

    def test_a_folder_from_an_earlier_run_with_the_same_number_is_emptied(self):
        mine = made(self.root, MINE)
        self.assertEqual(self.run_script(MINE), str(mine))
        self.assertEqual(list(mine.iterdir()), [])

    def test_a_folder_it_did_not_make_is_not_taken_over(self):
        mine = made(self.root, MINE, mark=False)
        folder = Path(self.run_script(MINE))
        self.assertEqual((folder.parent, folder.name[:4]), (self.base, "nlt."))
        self.assertTrue((mine / "file").exists())

    def test_a_folder_that_a_test_left_locked_is_removed_too(self):
        old = self.root / ended()
        for name, mode in (("no-write", 0o500), ("no-look", 0o000)):
            locked = old / name
            locked.mkdir(parents=True)
            (locked / "file").write_text("x")
            locked.chmod(mode)
        Path(f"{old}.mine").write_text("")
        self.assertEqual(self.run_script(MINE), str(self.root / MINE))
        self.assertFalse(old.exists())

    def test_without_the_short_place_a_run_gets_a_usual_temp_folder(self):
        wall, elsewhere, links = self.base / "wall", self.base / "elsewhere", self.base / "links"
        wall.write_text("a file, not a folder")
        made(elsewhere, ended())
        links.mkdir()
        (links / self.root.name).symlink_to(elsewhere)
        for place in (wall, links, "a/relative/path"):
            folder = Path(self.run_script(MINE, NOTCHLING_TEST_TEMP=str(place)))
            self.assertEqual((folder.parent, folder.name[:4]), (self.base, "nlt."))
            self.assertEqual(list(folder.iterdir()), [])
        self.assertEqual(len(list(elsewhere.iterdir())), 2)
        self.assertEqual(list(self.base.glob("nlt.*.mine")), [])

    def test_without_the_short_place_nextest_keeps_the_temp_folder_it_has(self):
        told = self.base / "env"
        told.write_text("")
        self.assertEqual(self.run_script(NEXTEST_ENV=str(told), NOTCHLING_TEST_TEMP=str(told)), "")
        self.assertEqual(told.read_text(), "")


def as_a_terminal_would():
    for number in (signal.SIGINT, signal.SIGQUIT, signal.SIGHUP, signal.SIGTERM, signal.SIGALRM):
        signal.signal(number, signal.SIG_DFL)


class TestRunTests(unittest.TestCase):
    def setUp(self):
        held = tempfile.TemporaryDirectory()
        self.addCleanup(held.cleanup)
        self.base = Path(held.name) / "a folder"
        self.temp = self.base / "tmp"
        self.temp.mkdir(parents=True)
        self.root = self.base / f"nlt-{os.getuid()}"
        self.program = self.write_program(TEST_NAME)

    def write_program(self, name):
        program = self.base / "deps" / name
        program.parent.mkdir(exist_ok=True)
        program.write_text(PROGRAM)
        program.chmod(0o755)
        return program

    def start(self, *args, program=None, runner=RUNNER, **env):
        base = {k: v for k, v in os.environ.items() if k not in ("NEXTEST", "NEXTEST_ENV", "PROBE_CODE")}
        base.update(TMPDIR=str(self.temp), NOTCHLING_TEST_TEMP=str(self.base))
        process = subprocess.Popen([str(runner), str(program or self.program), *args], env={**base, **env},
                                   cwd=self.base, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, start_new_session=True, preexec_fn=as_a_terminal_would)
        self.addCleanup(self.stop, process)
        return process

    def stop(self, process):
        if process.poll() is None:
            os.killpg(process.pid, signal.SIGKILL)
        process.wait(30)
        for pipe in (process.stdin, process.stdout, process.stderr):
            pipe.close()

    def report(self, *args, typed="", **how):
        process = self.start("report", *args, **how)
        out, err = process.communicate(typed.encode(), timeout=30)
        self.assertEqual(err, b"")
        return process, json.loads(out)

    def held(self, what="hold", **how):
        process = self.start(what, **how)
        self.assertTrue(select.select([process.stdout], [], [], 30)[0], "the program never started")
        word, pid, temp = process.stdout.readline().decode().rstrip("\n").split("\t")
        self.assertEqual(word, "ready")
        return process, pid, Path(temp)

    def left(self):
        return sorted(p.name for p in self.root.iterdir())

    def test_a_test_program_gets_a_folder_of_its_own_that_goes_with_it(self):
        process, said = self.report("--exact", "a b", "$HOME", typed="typed in")
        self.assertEqual((process.returncode, said["args"], said["stdin"]), (0, ["--exact", "a b", "$HOME"], "typed in"))
        self.assertEqual(Path(said["tmp"]), self.root / str(said["pid"]))
        self.assertEqual((self.left(), list(self.temp.iterdir())), ([], []))

    def test_cargo_is_told_to_use_it_where_there_is_a_shell(self):
        told = (TOOLS.parent / ".cargo/config.toml").read_text()
        self.assertEqual(told, "[target.'cfg(unix)']\nrunner = [\"tools/test-run.pl\"]\n")
        self.assertTrue(os.access(RUNNER, os.X_OK))

    def test_a_failed_run_ends_the_same_way_and_leaves_nothing(self):
        process, _ = self.report(PROBE_CODE="101")
        self.assertEqual((process.returncode, self.left()), (101, []))

    def test_a_program_that_is_killed_ends_the_same_way_and_leaves_nothing(self):
        for number in (signal.SIGKILL, signal.SIGABRT, signal.SIGFPE):
            process = self.start("die", str(int(number)))
            process.communicate(timeout=30)
            self.assertEqual((process.returncode, self.left()), (-number, []), number)

    def test_a_signal_for_the_run_reaches_the_test_program(self):
        for number in (signal.SIGHUP, signal.SIGINT, signal.SIGTERM, signal.SIGALRM):
            process, _, _ = self.held("catch")
            process.send_signal(number)
            self.assertTrue(select.select([process.stdout], [], [], 30)[0], f"{number.name} never arrived")
            said = process.stdout.readline()
            self.assertEqual((process.wait(30), said, self.left()), (7, f"{number.name}\n".encode(), []), number)

    def test_ctrl_c_and_a_time_limit_end_it_as_before(self):
        for number, send in ((signal.SIGINT, os.killpg), (signal.SIGALRM, os.kill), (signal.SIGTERM, os.killpg)):
            process, _, folder = self.held()
            self.assertTrue(folder.is_dir())
            send(process.pid, number)
            self.assertEqual((process.wait(30), self.left()), (-number, []), number)

    def test_a_folder_stays_while_its_program_runs_and_goes_with_the_next_run(self):
        process, pid, folder = self.held()
        process.kill()
        process.wait(30)
        self.report()
        self.assertEqual((folder, self.left()), (self.root / pid, [pid, f"{pid}.mine"]))
        process.stdin.close()
        self.assertTrue(select.select([process.stdout], [], [], 30)[0], "the program did not end")
        self.assertEqual(process.stdout.read(), b"")
        until = time.monotonic() + 30
        while folder.exists() and time.monotonic() < until:
            self.report()
        self.assertEqual(self.left(), [])

    def test_any_other_program_runs_exactly_as_before(self):
        for name in ("notchling", "probe-0123456789abcde", "probe-0123456789abcdefg"):
            process, said = self.report(program=self.write_program(name), typed="in", PROBE_CODE="3")
            self.assertEqual((process.returncode, said["pid"], said["tmp"], said["stdin"]),
                             (3, process.pid, str(self.temp), "in"), name)
        self.assertFalse(self.root.exists())

    def test_it_stands_aside_for_nextest_and_for_a_run_that_has_a_folder(self):
        given = self.temp / "nlt.abc123"
        given.mkdir()
        for env in ({"NEXTEST": "1"}, {"TMPDIR": str(given)}, {"TMPDIR": f"{given}/"}):
            process, said = self.report(**env)
            self.assertEqual((said["pid"], said["tmp"]), (process.pid, env.get("TMPDIR", str(self.temp))), env)
        self.assertFalse(self.root.exists())

    def test_without_the_short_place_a_run_still_has_a_folder_and_loses_it(self):
        wall = self.base / "wall"
        wall.write_text("a file, not a folder")
        _, said = self.report(NOTCHLING_TEST_TEMP=str(wall))
        folder = Path(said["tmp"])
        self.assertEqual((folder.parent, folder.name[:4]), (self.temp, "nlt."))
        self.assertEqual(list(self.temp.iterdir()), [])

    def test_a_repository_in_a_folder_with_spaces_works_too(self):
        tools = self.base / "my tools"
        tools.mkdir()
        for path in (RUNNER, SCRIPT):
            shutil.copy(path, tools / path.name)
        process, said = self.report(runner=tools / RUNNER.name)
        self.assertEqual((process.returncode, Path(said["tmp"]).parent, self.left()), (0, self.root, []))


if __name__ == "__main__":
    unittest.main()
