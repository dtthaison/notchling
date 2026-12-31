from __future__ import annotations

import os
import secrets
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import check_here as here
import check_runner as runner

ROOT = Path(__file__).resolve().parents[3]
RULES = ROOT / "crates/work/src/checks/check_box.sb"
LAUNCHCTL = "/bin/launchctl"
DEFAULTS = "/usr/bin/defaults"
WAITS = "import sys; sys.stdin.read()"


def works():
    if sys.platform != "darwin" or not os.path.exists(runner.SANDBOX_EXEC):
        return False
    tried = subprocess.run([runner.SANDBOX_EXEC, "-p", "(version 1)(allow default)", "/usr/bin/true"],
                           capture_output=True, timeout=10)
    return tried.returncode == 0


@unittest.skipUnless(works(), "no sandbox can start here")
class BoxTests(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="check-box-test-")).resolve()
        self.addCleanup(shutil.rmtree, self.tmp, True)
        self.home = self.tmp / "home"
        self.home.mkdir()
        self.box = here.Box(RULES.read_text(encoding="utf-8"), self.home)
        self.room = here.Room(self.tmp / "room")
        self.addCleanup(os.close, self.room.note)
        for path in (self.room.repo, self.room.target):
            path.mkdir()

    def run_in(self, argv, room=None, **more):
        room = room or self.room
        env = {"HOME": str(room.home), "TMPDIR": str(room.tmp), "PATH": here.tool_path(self.home, None), "LC_ALL": "C",
               **more}
        return subprocess.run(self.box.fence(argv, room.writes), cwd=room.repo, env=env, stdin=subprocess.DEVNULL,
                              capture_output=True, text=True, timeout=30)

    def denied(self, argv):
        done = self.run_in(argv)
        self.assertNotEqual(done.returncode, 0, done.stdout)
        return done.stdout + done.stderr

    def waiting(self, argv):
        child = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.addCleanup(child.stdout.close)
        self.addCleanup(child.wait, 10)
        self.addCleanup(child.stdin.close)
        return child

    def test_it_works_in_its_own_folders(self):
        done = self.run_in(["/bin/bash", "-c", "set -e; echo a > f; cat f; cat <(echo b); mktemp -d; id -un; date"])
        self.assertEqual(done.returncode, 0, done.stderr)

    def test_it_links_a_program_with_every_set_of_tools_this_mac_has(self):
        (self.room.repo / "one.c").write_text("int main(void) { return 0; }\n")
        for link in runner.DEVELOPER[1:]:
            developer = here.developer_folder(link, (link,))
            if developer is None:
                continue
            tools = {"DEVELOPER_DIR": developer, "SDKROOT": here.sdk_of(developer),
                     "PATH": here.tool_path(self.home, developer)}
            for name in ("cc", "clang"):
                done = self.run_in(["/bin/sh", "-c", f"{name} one.c -o one && ./one"], **tools)
                self.assertEqual(done.returncode, 0, f"{developer} {name}: {done.stderr}")

    def test_it_ends_no_process_outside(self):
        other = here.Room(self.tmp / "other")
        self.addCleanup(os.close, other.note)
        for path in (other.repo, other.target):
            path.mkdir()
        python = os.path.realpath(sys.executable)
        plain = self.waiting([python, "-c", WAITS])
        boxed = self.waiting(self.box.fence(["/bin/cat"], other.writes))
        boxed.stdin.write(b"up\n")
        boxed.stdin.flush()
        self.assertEqual(boxed.stdout.readline(), b"up\n")
        for victim in (plain, boxed):
            self.assertIn("not permitted", self.denied(["/bin/kill", "-9", str(victim.pid)]))
            self.assertIsNone(victim.poll())
        own = self.run_in(["/bin/bash", "-c", "cat <(sleep 20) & kill -9 $! && echo ended"])
        self.assertEqual(own.stdout, "ended\n", own.stderr)

    def test_it_hands_no_job_to_launchd(self):
        label = f"app.notchling.test-{secrets.token_hex(8)}"
        made = self.room.home / "made"
        try:
            self.denied([LAUNCHCTL, "submit", "-l", label, "--", "/usr/bin/touch", str(made)])
            there = subprocess.run([LAUNCHCTL, "list", label], capture_output=True, timeout=10).returncode == 0
        finally:
            subprocess.run([LAUNCHCTL, "remove", label], capture_output=True, timeout=10)
        self.assertFalse(there)
        self.assertFalse(made.exists())

    def test_it_changes_and_reads_no_preference(self):
        domain = f"app.notchling.test-{secrets.token_hex(8)}"
        try:
            self.denied([DEFAULTS, "write", domain, "key", "value"])
            there = subprocess.run([DEFAULTS, "read", domain], capture_output=True, timeout=10).returncode == 0
        finally:
            subprocess.run([DEFAULTS, "delete", domain], capture_output=True, timeout=10)
        self.assertFalse(there)

    def test_it_reads_no_other_folder_beside_its_own(self):
        away = Path(tempfile.mkdtemp(prefix="check-box-away-")).resolve()
        self.addCleanup(shutil.rmtree, away, True)
        shared = Path(tempfile.mkdtemp(prefix="check-box-away-", dir="/tmp")).resolve()
        self.addCleanup(shutil.rmtree, shared, True)
        for folder in (away, shared, self.home):
            (folder / "secret").write_text("made up")
            self.assertIn("not permitted", self.denied(["/bin/cat", str(folder / "secret")]))
            self.assertIn("not permitted", self.denied(["/bin/ls", str(folder)]))
            self.denied(["/usr/bin/touch", str(folder / "written")])
            self.denied(["/bin/ln", str(folder / "secret"), "linked"])
            self.assertEqual(os.listdir(folder), ["secret"])
        for folder in ("/Volumes", "/tmp/", str(self.tmp), os.path.expanduser("~")):
            self.assertIn("not permitted", self.denied(["/bin/ls", folder]))

    def test_it_reaches_no_port(self):
        with socket.create_server(("127.0.0.1", 0)) as server:
            port = server.getsockname()[1]
            code = f"exec 3<>/dev/tcp/127.0.0.1/{port}"
            self.assertIn("not permitted", self.denied(["/bin/bash", "-c", code]))
            with socket.create_connection(("127.0.0.1", port), 5):
                pass

    def test_it_may_not_swap_a_room_for_a_link_or_make_a_file_stay(self):
        for part in here.ROOM_PARTS:
            self.denied(["/bin/mv", str(self.room.folder / part), str(self.room.tmp / "moved")])
            self.denied(["/bin/rmdir", str(self.room.folder / part)])
            self.assertTrue((self.room.folder / part).is_dir())
        self.denied(["/bin/ln", "-s", "/", str(self.room.folder / "more")])
        self.run_in(["/usr/bin/touch", "kept"])
        self.denied(["/usr/bin/chflags", "uchg", "kept"])

    def test_it_sees_no_other_process(self):
        victim = self.waiting([os.path.realpath(sys.executable), "-c", WAITS])
        self.denied(["/usr/sbin/sysctl", "kern.proc.all"])
        self.denied(["/usr/bin/pgrep", "-f", "sys.stdin.read"])
        victim.send_signal(signal.SIGCONT)
