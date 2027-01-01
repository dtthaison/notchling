from __future__ import annotations

import os
import unittest
from pathlib import Path
from unittest import mock

import check_here as here
import check_runner as runner
from .test_check_here import FULL, Here, Shell, advise, grants, unboxed
from .test_check_runner import Fakes

XCODE = "Applications/Some.app/Contents/Developer"
DAY = 86400


def rules_of(argv):
    return argv[argv.index("-p") + 1]


class ReadsTests(unittest.TestCase):
    def test_an_app_adds_only_its_named_parts(self):
        contents = Path("Applications/Some.app/Contents")
        self.assertEqual(here.app_reads(XCODE),
                         [contents / part for part in ("SharedFrameworks", "Frameworks", "Info.plist")])

    def test_tools_outside_an_app_add_nothing(self):
        for developer in (None, "Library/Developer/CommandLineTools", "Some.app/Developer", "Some/Contents/Developer",
                          "Some.app/Contents/Developer/more"):
            self.assertEqual(here.app_reads(developer), [])


class SocketTests(unittest.TestCase):
    def test_only_the_folders_of_a_room_may_hold_a_socket(self):
        rig = Here(self).ready()
        _, fakes = rig.here()
        for argv in fakes.boxes:
            own = [path for path in grants(argv, "W") if path.name == "own"]
            self.assertEqual(grants(argv, "S"), [] if own else grants(argv, "W"))
            self.assertEqual("AF_UNIX" in rules_of(argv), not own)

    def test_no_rule_names_a_port_or_any_socket_outside_a_folder(self):
        rig = Here(self).ready()
        _, fakes = rig.here()
        shell = rules_of(next(argv for argv in fakes.boxes if unboxed(argv)[0] == "/bin/bash"))
        opened = [line for line in shell.splitlines() if line.startswith("(allow") and "network" in line]
        self.assertTrue(opened)
        for line in opened:
            self.assertRegex(line, r'^\(allow network-(bind \(local|outbound \(remote) unix-socket '
                                   r'\(subpath \(param "S\d+"\)\)\)\)$')


class ShortTests(unittest.TestCase):
    def test_each_room_gets_a_short_folder_nobody_else_may_open(self):
        rig = Here(self).ready()
        modes, shell = {}, Shell([("-p a --lib", "x")], on_base=("x",))

        def process(argv, cwd, env, deadline):
            if unboxed(argv)[0] in ("/bin/bash", "cargo"):
                place = Path(env["TMPDIR"])
                modes[place] = place.stat().st_mode & 0o777
                shorts = [path for path in grants(argv, "W") if path.parent == rig.options.short]
                self.assertEqual(shorts, [place])
            return shell(argv, cwd, env, deadline)

        rig.here(process)
        self.assertEqual(modes, {rig.options.short / "0": 0o700, rig.options.short / "1": 0o700})

    def test_the_base_leaves_no_short_folder_and_the_check_starts_at_the_first(self):
        rig = Here(self).ready()
        rig.warm()
        self.assertEqual(os.listdir(rig.options.short), [])
        rig.here()
        self.assertEqual(os.listdir(rig.options.short), ["0"])

    def test_what_is_written_there_counts_against_the_disk(self):
        rig = Here(self).ready()
        watched, real = [], here.Disk

        def noted(folders, *more):
            watched.append(folders)
            return real(folders, *more)

        with mock.patch.object(here, "Disk", noted):
            rig.here()
        self.assertIn(rig.options.short, watched[0])


class AdvisoryTests(unittest.TestCase):
    def rig(self, tool=True):
        rig = Here(self)
        rig.drop(manifest=FULL)
        if tool:
            rig.has_deny()
        return rig

    def fetches(self, rig, found=True, code=0):
        fakes = Fakes()

        def process(argv, cwd, env, deadline):
            if argv[:2] == ["cargo", "deny"]:
                self.assertTrue((Path(cwd) / "Cargo.lock").is_file())
                made = Path(env["CARGO_HOME"]) / "advisory-dbs"
                made.mkdir()
                if found:
                    (made / "db-1").mkdir()
                    (made / "db-1/note").write_text("new")
                fakes(argv, cwd, env, deadline)
                return runner.Process(code, b"no route to the database\n")
            return fakes(argv, cwd, env, deadline)

        return process, fakes

    def denies(self, fakes):
        return [call for call in fakes.calls if call[:2] == ["cargo", "deny"]]

    def test_the_database_is_fetched_with_the_network_kept_and_copied_in(self):
        rig = self.rig()
        process, fakes = self.fetches(rig)
        ready, _ = rig.fetch(process)
        self.assertEqual(self.denies(fakes), [["cargo", "deny", "--locked", "fetch", "db"]])
        self.assertEqual((ready / "cargo-home/advisory-dbs/db-1/note").read_text(), "new")
        shell, seen = Shell(code=0), []

        def check(argv, cwd, env, deadline):
            if unboxed(argv)[0] == "/bin/bash":
                seen.append((Path(env["CARGO_HOME"]) / "advisory-dbs/db-1/note").read_text())
                seen.append(env.get("NOTCHLING_CHECK_ADVISORIES"))
            return shell(argv, cwd, env, deadline)

        content, _ = rig.here(check)
        self.assertEqual((seen, content["steps"][0].get("missing")), (["new", None], None))

    def test_a_kept_lock_only_gets_the_database_it_lacks(self):
        rig = self.rig()
        ready = rig.warm_cache(rig.locks())
        process, fakes = self.fetches(rig)
        rig.fetch(process)
        self.assertEqual([call[1] for call in fakes.calls if call[0] == "cargo"], ["deny"])
        self.assertTrue(here.advised(ready, here.FRESH_S))
        fakes.calls.clear()
        rig.fetch(process)
        self.assertEqual(fakes.calls, [])

    def test_an_old_database_is_fetched_again_and_kept_when_that_fails(self):
        for code, text in ((1, "old"), (0, "new")):
            rig = self.rig()
            ready = rig.warm_cache(rig.locks())
            kept = advise(ready)
            os.utime(kept, (kept.stat().st_mtime - 30 * DAY,) * 2)
            process, fakes = self.fetches(rig, code=code)
            rig.fetch(process)
            self.assertEqual(len(self.denies(fakes)), 1)
            self.assertEqual([path.read_text() for path in ready.rglob("note")], [text])

    def test_a_database_that_is_not_whole_is_not_kept(self):
        for found, code in ((False, 0), (False, 1), (True, 1)):
            rig = self.rig()
            process, _ = self.fetches(rig, found=found, code=code)
            ready, _ = rig.fetch(process)
            self.assertFalse((ready / "cargo-home/advisory-dbs").exists())

    def test_without_the_database_only_the_advisories_are_left_out_and_the_log_says_why(self):
        rig = self.rig()
        process, _ = self.fetches(rig, code=1)
        rig.fetch(process)
        content, fakes = rig.here()
        env = fakes.envs[[c[0] for c in fakes.calls].index("/bin/bash")]
        self.assertEqual((env.get("NOTCHLING_CHECK_ADVISORIES"), env.get("NOTCHLING_CHECK_DENY")), ("0", None))
        step = content["steps"][0]
        self.assertEqual((step["result"], step["missing"]), ("pass", ["advisory-db"]))
        log = (rig.root / "job-1/out/full.log").read_text()
        self.assertIn("No advisory database from the last 7 days is here", log)
        self.assertIn("no route to the database", log)
        self.assertIn("checks ran", log)

    def test_a_database_older_than_a_week_counts_as_left_out_and_the_log_says_why(self):
        for days, missing in ((6, None), (8, ["advisory-db"])):
            rig = self.rig()
            kept = advise(rig.warm_cache(rig.locks()))
            os.utime(kept, (kept.stat().st_mtime - days * DAY,) * 2)
            process, _ = self.fetches(rig, code=1)
            rig.fetch(process)
            step = rig.here()[0]["steps"][0]
            log = (rig.root / "job-1/out/full.log").read_text()
            self.assertEqual((step["result"], step.get("missing")), ("pass", missing))
            for said in ("No advisory database from the last 7 days", "no route to the database"):
                self.assertEqual(said in log, missing is not None, log)

    def test_the_fetch_uses_the_real_git_too(self):
        rig, seen = self.rig(), []
        process, _ = self.fetches(rig)

        def noted(argv, cwd, env, deadline):
            if argv[:2] == ["cargo", "deny"]:
                seen.append(os.readlink(Path(env["PATH"].split(":")[0]) / "git"))
            return process(argv, cwd, env, deadline)

        with mock.patch.object(here, "developer_folder", return_value="Tools"):
            rig.fetch(noted)
        self.assertEqual(seen, ["Tools/usr/bin/git"])

    def test_time_running_out_on_the_database_fails_no_fetch(self):
        rig = self.rig()

        def process(argv, cwd, env, deadline):
            if argv[:2] == ["cargo", "deny"]:
                raise runner.Deadline()
            return Fakes()(argv, cwd, env, deadline)

        ready, _ = rig.fetch(process)
        self.assertFalse(here.advised(ready, here.ADVISED_S))

    def test_a_mac_without_the_tool_asks_for_no_database(self):
        rig = self.rig(tool=False)
        process, fakes = self.fetches(rig)
        with mock.patch.object(here, "PREFIXES", ()):
            rig.fetch(process)
        self.assertEqual(self.denies(fakes), [])

    def test_the_script_asks_for_the_other_parts_when_the_database_is_missing(self):
        text = (Path(runner.__file__).resolve().parents[1] / "check.sh").read_text(encoding="utf-8")
        self.assertIn('"${NOTCHLING_CHECK_ADVISORIES:-1}" != "1"', text)
        self.assertIn("DENY_PARTS=(bans licenses sources)", text)


if __name__ == "__main__":
    unittest.main()
