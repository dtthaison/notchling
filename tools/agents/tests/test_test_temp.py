from __future__ import annotations

import os
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / "test-temp.sh"
MINE = str(os.getpid())


def ended():
    process = subprocess.Popen(["true"], stdin=subprocess.DEVNULL)
    process.wait(timeout=30)
    return str(process.pid)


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

    def test_a_run_gets_a_folder_only_its_owner_can_open(self):
        folder = Path(self.run_script(MINE))
        self.assertEqual(folder, self.root / MINE)
        self.assertEqual(folder.stat().st_mode & 0o777, 0o700)
        self.assertEqual(self.root.stat().st_mode & 0o777, 0o700)

    def test_nextest_is_told_through_its_file(self):
        told = self.base / "env"
        self.assertEqual(self.run_script(NEXTEST_ENV=str(told)), "")
        self.assertEqual(told.read_text(), f"TMPDIR={self.root / MINE}\n")

    def test_only_folders_of_runs_that_ended_are_removed(self):
        gone, runs, not_ours = ended(), self.running(), "1"
        for name in (gone, runs, not_ours, "notes", "12ab"):
            (self.root / name).mkdir(parents=True)
            (self.root / name / "file").write_text("x")
        self.run_script(MINE)
        left = {p.name for p in self.root.iterdir()}
        self.assertEqual(left, {runs, not_ours, "notes", "12ab", MINE})
        self.assertTrue((self.root / runs / "file").exists())

    def test_a_folder_from_an_earlier_run_with_the_same_number_is_emptied(self):
        mine = self.root / MINE
        mine.mkdir(parents=True)
        (mine / "old").write_text("x")
        self.run_script(MINE)
        self.assertEqual(list(mine.iterdir()), [])

    def test_a_folder_that_a_test_left_locked_is_removed_too(self):
        old = self.root / ended()
        for name, mode in (("no-write", 0o500), ("no-look", 0o000)):
            locked = old / name
            locked.mkdir(parents=True)
            (locked / "file").write_text("x")
            locked.chmod(mode)
        self.assertEqual(self.run_script(MINE), str(self.root / MINE))
        self.assertFalse(old.exists())

    def test_without_the_short_place_a_run_gets_a_usual_temp_folder(self):
        wall, elsewhere, links = self.base / "wall", self.base / "elsewhere", self.base / "links"
        wall.write_text("a file, not a folder")
        (elsewhere / ended()).mkdir(parents=True)
        links.mkdir()
        (links / self.root.name).symlink_to(elsewhere)
        for place in (wall, links, "a/relative/path"):
            folder = Path(self.run_script(MINE, NOTCHLING_TEST_TEMP=str(place)))
            self.assertEqual((folder.parent, folder.name[:4]), (self.base, "nlt."))
            self.assertEqual(list(folder.iterdir()), [])
        self.assertEqual(len(list(elsewhere.iterdir())), 1)

    def test_without_the_short_place_nextest_keeps_the_temp_folder_it_has(self):
        told = self.base / "env"
        told.write_text("")
        self.assertEqual(self.run_script(NEXTEST_ENV=str(told), NOTCHLING_TEST_TEMP=str(told)), "")
        self.assertEqual(told.read_text(), "")


if __name__ == "__main__":
    unittest.main()
