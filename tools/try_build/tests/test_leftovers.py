import json
import os
import shutil
import unittest
from unittest import mock

import leftovers
import procs
from .places import need_the_programs, short_folder

EARLY, LATE = "Mon Dec 28 08:00:00 2026", "Mon Dec 28 09:00:00 2026"
OWNER = {"pid": 70, "started": EARLY}


class Leftovers(unittest.TestCase):
    def setUp(self):
        self.base = short_folder()
        self.addCleanup(shutil.rmtree, self.base, True)

    def folder(self, name, mark=OWNER, mode=0o700):
        path = os.path.join(self.base, name)
        os.mkdir(path)
        os.chmod(path, mode)
        if mark is not None:
            self.write(path, leftovers.MARK, mark)
        return path

    def write(self, folder, name, value):
        with open(os.path.join(folder, name), "w") as out:
            json.dump(value, out)

    def abandoned(self, rows):
        return [os.path.basename(path) for path in leftovers.abandoned(self.base, lambda: rows)]

    def test_only_a_marked_folder_without_its_owner_is_left_behind(self):
        self.folder("nltry-gone")
        self.folder("nltry-alive", {"pid": 71, "started": EARLY})
        self.folder("nltry-reused", {"pid": 72, "started": EARLY})
        self.folder("nltry-unmarked", None)
        self.folder("nltry-odd", ["x"])
        self.folder("nltry-open", mode=0o755)
        self.folder("other")
        os.symlink(self.folder("aside"), os.path.join(self.base, "nltry-link"))
        rows = {71: procs.Row(1, 71, EARLY, "x"), 72: procs.Row(1, 72, LATE, "x")}
        self.assertEqual(self.abandoned(rows), ["nltry-gone", "nltry-reused"])

    def test_a_folder_of_this_run_is_not_left_behind(self):
        need_the_programs()
        leftovers.claim(self.folder("nltry-mine", None))
        self.assertEqual(self.abandoned(procs.table()), [])

    def test_the_folders_are_read_before_the_programs(self):
        gone = self.folder("nltry-gone")

        def table():
            self.folder("nltry-young", {"pid": 73, "started": LATE})
            return {}

        self.assertEqual(list(leftovers.abandoned(self.base, table)), [gone])

    def test_noted_programs_are_stopped_by_number_and_start(self):
        folder = self.folder("nltry-gone")
        sockets = os.path.join(self.base, "sockets")
        os.mkdir(sockets)
        self.write(folder, "01.json", {"processes": {"10": EARLY, "11": EARLY}, "sockets": [sockets, "/tmp"]})
        rows = {10: procs.Row(1, 10, EARLY, "ours"), 11: procs.Row(1, 11, LATE, "a stranger")}
        keeper = procs.Keeper(folder, None, lambda: dict(rows), lambda pid, number: rows.pop(pid))
        with mock.patch.object(procs, "SOCKETS", procs.re.compile(procs.re.escape(sockets))):
            self.assertEqual(leftovers.sweep(folder, keeper), [])
        self.assertEqual((set(rows), os.listdir(self.base)), ({11}, []))

    def test_a_folder_stays_while_its_programs_do(self):
        folder = self.folder("nltry-gone")
        keeper = mock.Mock(kept={}, sockets=set(), stop=lambda: [10])
        self.assertEqual(leftovers.sweep(folder, keeper), [10])
        self.assertTrue(os.path.isdir(folder))

    def test_only_claudes_own_socket_folders_go(self):
        folder = self.folder("nltry-gone")
        names = ["/tmp", "/tmp/cc-daemon-501", "/tmp/cc-daemon-501/../x", "/tmp/cc-daemon-501/0123abcd/..", "/tmp/cc-daemon-501/0123abcd"]
        self.write(folder, "01.json", {"sockets": names})
        keeper = mock.Mock(kept={}, sockets=set(), stop=lambda: [10])
        leftovers.sweep(folder, keeper)
        self.assertEqual(keeper.sockets, {"/tmp/cc-daemon-501/0123abcd"})


if __name__ == "__main__":
    unittest.main()
