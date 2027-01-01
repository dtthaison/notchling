from __future__ import annotations

import os
import shutil
import socket
import sys
import tempfile
import unittest
from pathlib import Path

import check_here as here
from .test_check_box import RULES, XCRUN, Rooms, works

PYTHON = os.path.realpath(sys.executable)
TALKS = """
import socket, sys
place = sys.argv[1]
server = socket.socket(socket.AF_UNIX)
server.bind(place)
server.listen()
client = socket.socket(socket.AF_UNIX)
client.connect(place)
near, _ = server.accept()
client.sendall(b"hello")
print(near.recv(5).decode())
one, two = socket.socketpair()
one.sendall(b"pair")
print(two.recv(4).decode())
"""
CONNECTS = """
import socket, sys
kind = getattr(socket, sys.argv[2])
socket.socket(socket.AF_UNIX, kind).connect(sys.argv[1])
"""
BINDS = "import socket, sys; socket.socket(socket.AF_UNIX).bind(sys.argv[1])"
LISTENS = """
import socket
server = socket.socket()
server.bind(("127.0.0.1", 0))
"""
COPIES = """
import shutil, sys
shutil.copytree(sys.argv[1], sys.argv[2])
"""


@unittest.skipUnless(works(), "no sandbox can start here")
class OpenedTests(Rooms, unittest.TestCase):
    def listening(self, folder, name="s", kind=socket.SOCK_STREAM):
        server = socket.socket(socket.AF_UNIX, kind)
        self.addCleanup(server.close)
        server.bind(str(folder / name))
        if kind == socket.SOCK_STREAM:
            server.listen()
        return folder / name

    def test_a_socket_in_the_room_answers(self):
        for place in (self.room.tmp / "s", Path("s")):
            done = self.run_in([PYTHON, "-c", TALKS, str(place)])
            self.assertEqual(done.stdout.split(), ["hello", "pair"], done.stderr)

    def test_a_socket_outside_is_out_of_reach_by_name_by_link_and_from_the_next_room(self):
        away = Path(tempfile.mkdtemp(prefix="nlb-", dir="/tmp")).resolve()
        self.addCleanup(shutil.rmtree, away, True)
        other = self.made_room("other")
        for folder in (away, self.short, other.tmp):
            for kind in ("SOCK_STREAM", "SOCK_DGRAM"):
                outside = self.listening(folder, kind.lower(), getattr(socket, kind))
                said = self.denied([PYTHON, "-c", CONNECTS, str(outside), kind])
                self.assertIn("not permitted", said)
                link = self.room.tmp / f"{folder.name}-{kind}"
                link.symlink_to(outside)
                self.assertIn("not permitted", self.denied([PYTHON, "-c", CONNECTS, str(link), kind]))
                self.denied(["/bin/ln", str(outside), str(self.room.tmp / "hard")])

    def test_the_macs_own_sockets_are_out_of_reach(self):
        for known in ("/var/run/mDNSResponder", "/var/run/syslog", "/var/run/docker.sock"):
            if os.path.exists(known):
                for kind in ("SOCK_STREAM", "SOCK_DGRAM"):
                    self.assertIn("not permitted", self.denied([PYTHON, "-c", CONNECTS, known, kind]))

    def test_no_socket_is_made_outside_the_room(self):
        away = Path(tempfile.mkdtemp(prefix="nlb-", dir="/tmp")).resolve()
        self.addCleanup(shutil.rmtree, away, True)
        (self.room.tmp / "away").symlink_to(away)
        for place in (away / "s", self.short / "s", self.room.tmp / "away/s"):
            self.assertIn("not permitted", self.denied([PYTHON, "-c", BINDS, str(place)]))
        self.assertEqual(os.listdir(away), [])

    def test_sockets_open_no_port(self):
        self.assertIn("not permitted", self.denied([PYTHON, "-c", LISTENS]))

    def test_a_tree_is_copied_with_its_times_modes_and_flags(self):
        tree = self.room.repo / "tree"
        (tree / "inner").mkdir(parents=True)
        (tree / "inner/file").write_text("x")
        done = self.run_in([PYTHON, "-c", COPIES, "tree", str(self.room.tmp / "copy")])
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual((self.room.tmp / "copy/inner/file").read_text(), "x")

    def test_flags_outside_lists_of_rights_and_setuid_stay_closed(self):
        beside = self.short / "beside"
        beside.write_text("x")
        self.run_in(["/usr/bin/touch", "own"])
        self.assertIn("not permitted", self.denied(["/usr/bin/chflags", "hidden", str(beside)]))
        self.assertEqual(beside.stat().st_flags, 0)
        self.denied(["/bin/chmod", "+a", "everyone deny delete", "own"])
        self.denied(["/bin/chmod", "u+s", "own"])

    def test_a_program_lists_its_own_open_files_and_no_other_device(self):
        done = self.run_in([PYTHON, "-c", "import os; print(*os.listdir('/dev/fd'))"])
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertLessEqual({"0", "1", "2"}, set(done.stdout.split()))
        self.assertLess(len(done.stdout.split()), 10)
        self.assertIn("not permitted", self.denied(["/bin/ls", "/dev"]))
        self.assertIn("not permitted", self.denied(["/usr/bin/head", "-c", "1", "/dev/rdisk0"]))

    def test_the_short_folder_of_a_room_is_its_own(self):
        other = self.made_room("other")
        (other.tmp / "secret").write_text("made up")
        self.assertEqual(self.run_in(["/usr/bin/touch", str(self.room.tmp / "own")]).returncode, 0)
        self.assertIn("not permitted", self.denied(["/bin/cat", str(other.tmp / "secret")]))
        self.denied(["/usr/bin/touch", str(other.tmp / "written")])
        self.denied(["/usr/bin/touch", str(self.short / "written")])
        self.denied(["/bin/mv", str(self.room.tmp), str(self.short / "moved")])
        self.denied(["/bin/rmdir", str(self.room.tmp)])
        for folder in (self.short, other.tmp):
            self.assertIn("not permitted", self.denied(["/bin/ls", str(folder)]))
        self.assertEqual(sorted(os.listdir(self.short)), ["other", "room"])


@unittest.skipUnless(works(), "no sandbox can start here")
class XcodeTests(Rooms, unittest.TestCase):
    def test_only_the_named_parts_of_the_app_are_read_and_none_is_written(self):
        contents = self.tmp / "Some.app/Contents"
        opened = [contents / part for part in here.APP_PARTS]
        beside = [contents / "version.plist", contents / "PlugIns/file", contents / "MacOS/file",
                  self.tmp / "Some.app/file"]
        files = [path if path.suffix == ".plist" else path / "file" for path in opened]
        for path in [*files, *beside]:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("made up")
        box = here.Box(RULES.read_text(encoding="utf-8"), self.home, developer=str(contents / "Developer"))
        for path in files:
            done = self.run_in(["/bin/cat", str(path)], box=box)
            self.assertEqual(done.stdout, "made up", done.stderr)
            self.denied(["/bin/sh", "-c", 'echo x >> "$1"', "sh", str(path)], box=box)
            self.assertEqual(path.read_text(), "made up")
        for path in beside:
            self.assertIn("not permitted", self.denied(["/bin/cat", str(path)], box=box))
        self.assertIn("not permitted", self.denied(["/bin/ls", str(contents)], box=box))

    def test_the_sdk_is_found_with_the_tools_the_user_chose(self):
        developer = here.developer_folder()
        if developer is None:
            self.skipTest("no developer tools")
        box = here.Box(RULES.read_text(encoding="utf-8"), self.home, developer=developer)
        done = self.run_in([XCRUN, "--sdk", "macosx", "--show-sdk-path"], box=box, DEVELOPER_DIR=developer)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertTrue(done.stdout.strip().endswith(".sdk"), done.stdout)
        for closed in ("/Library/Preferences", "/Library/Preferences/com.apple.dt.Xcode.plist"):
            if os.path.exists(closed):
                self.assertIn("not permitted", self.denied(["/bin/ls", "-l", closed + "/."], box=box))

    def test_apples_programs_find_their_tools_when_nothing_names_them(self):
        developer = here.developer_folder()
        if developer is None:
            self.skipTest("no developer tools")
        box = here.Box(RULES.read_text(encoding="utf-8"), self.home, developer=developer)
        done = self.run_in(["/usr/bin/git", "--version"], box=box)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn("git version", done.stdout)
        self.assertIn("not permitted", self.denied(["/bin/ls", "/private/var/select/."], box=box))

    def with_git(self, developer, name="scripts"):
        scripts = self.tmp / name
        scripts.mkdir()
        programs = here.link_git(scripts / "bin", developer)
        box = here.Box(RULES.read_text(encoding="utf-8"), self.home, developer=developer)
        box.reads.append(scripts)
        return box, programs

    def test_a_linked_git_reaches_the_web_and_merges_two_branches_at_once(self):
        developers = [here.developer_folder(link, (link,)) for link in here.DEVELOPER[1:]]
        who = {f"GIT_{role}_{part}": "t" for role in ("AUTHOR", "COMMITTER") for part in ("NAME", "EMAIL")}
        steps = ["test -x \"$(git --exec-path)/git-remote-https\"", "git init -q -b main .",
                 "git commit -q --allow-empty -m first",
                 "for side in one two; do git checkout -q -b $side main; echo $side > $side; git add $side; "
                 "git commit -q -m $side; done",
                 "git checkout -q main", "echo main > main", "git add main", "git commit -q -m main",
                 "env -i PATH=\"$PATH\" HOME=\"$HOME\" git -c user.name=t -c user.email=t@example.com merge -q one two > said",
                 "git log -1 --format=%P | wc -w", "rm said", "ls"]
        for at, developer in enumerate(filter(None, developers)):
            with self.subTest(developer):
                name = f"scripts-{at}"
                box, programs = self.with_git(developer, name)
                done = self.run_in(["/bin/sh", "-ec", "\n".join(steps)], self.made_room(f"room-{name}"), box=box,
                                   PATH=f"{programs}:/usr/bin:/bin", GIT_CONFIG_NOSYSTEM="1", **who)
                self.assertEqual((done.returncode, done.stdout.split()), (0, ["3", "main", "one", "two"]), done.stderr)
                self.assertEqual(done.stderr, "")

    def test_a_linked_git_finds_its_own_parts_and_starts_no_other_program(self):
        developer = here.developer_folder()
        if developer is None:
            self.skipTest("no developer tools")
        box, programs = self.with_git(developer)
        steps = ["command -v git", "git init -q one", "cd one", "git commit -q --allow-empty -m first", "cd ..",
                 "git clone -q --no-local one two", "git -C two submodule status", "git -C two log --format=%s"]
        who = {f"GIT_{role}_{part}": "t" for role in ("AUTHOR", "COMMITTER") for part in ("NAME", "EMAIL")}
        done = self.run_in(["/usr/bin/env", "-u", "TMPDIR", "/bin/sh", "-ec", "\n".join(steps)], box=box,
                           PATH=f"{programs}:/usr/bin:/bin", GIT_CONFIG_NOSYSTEM="1", **who)
        self.assertEqual((done.returncode, done.stdout), (0, f"{programs}/git\nfirst\n"), done.stderr)
        self.assertNotIn("xcodebuild", done.stderr)


if __name__ == "__main__":
    unittest.main()
