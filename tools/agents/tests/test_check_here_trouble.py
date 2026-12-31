from __future__ import annotations

import errno
import io
import json
import os
import shutil
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import check_here as here
import check_runner as runner
from .test_check_here import FULL, Here, Shell, unboxed
from .test_check_runner import commit, git

GB = 1024**3


class MissingTests(unittest.TestCase):
    def check(self, manifest=FULL, installed=b"", code=0, files=None):
        rig = Here(self)
        if files:
            rig.head = commit(rig.repo, files, "more")
        rig.ready(manifest)
        tool = rig.home / ".cargo/bin/cargo-deny"
        tool.parent.mkdir(parents=True)
        tool.write_text("")
        tool.chmod(0o755)
        shell = Shell(code=0)

        def process(argv, cwd, env, deadline):
            if unboxed(argv)[0] == "rustup":
                self.assertEqual(argv[0], runner.SANDBOX_EXEC)
                return runner.Process(code, installed)
            return shell(argv, cwd, env, deadline)

        content, _ = rig.here(process)
        env = shell.envs[[c[0] for c in shell.calls].index("/bin/bash")]
        return content["steps"][0], env.get("NOTCHLING_CHECK_WINDOWS")

    def test_a_mac_without_the_windows_target_skips_that_part_and_says_so(self):
        for installed, code in ((b"aarch64-apple-darwin\n", 0), (b"", 1)):
            step, asked = self.check(installed=installed, code=code)
            self.assertEqual((step["result"], step.get("missing"), asked), ("pass", [here.WINDOWS], "0"))

    def test_a_mac_with_the_windows_target_runs_that_part(self):
        step, asked = self.check(installed=f"aarch64-apple-darwin\n{here.WINDOWS}\n".encode())
        self.assertEqual((step["result"], step.get("missing"), asked), ("pass", None, None))

    def test_a_check_that_never_builds_for_windows_lacks_nothing(self):
        step, _ = self.check({"kinds": ["docs"]}, installed=b"")
        self.assertNotIn("missing", step)
        crate = {"crates/a/Cargo.toml": '[package]\nname = "a"\n', "crates/a/src/lib.rs": "\n"}
        step, asked = self.check({"kinds": ["docs"]}, installed=b"", files=crate)
        self.assertEqual((step["missing"], asked), ([here.WINDOWS], "0"))

    def test_the_script_skips_the_part_it_is_told_to(self):
        text = (Path(runner.__file__).resolve().parents[1] / "check.sh").read_text(encoding="utf-8")
        calls = [i for i, line in enumerate(text.splitlines()) if "sh tools/check-windows.sh" in line]
        lines = text.splitlines()
        self.assertEqual(len(calls), 2)
        for at in calls:
            self.assertIn('"${NOTCHLING_CHECK_WINDOWS:-1}" == "1"', lines[at - 1])


class DocsTests(unittest.TestCase):
    def test_a_docs_check_reruns_only_the_tests_of_the_changed_crates(self):
        rig = Here(self)
        git(rig.repo, "checkout", "-q", "main")
        rig.base = commit(rig.repo, {
            "crates/a/Cargo.toml": '[package]\nname = "one-a"\n', "crates/a/src/lib.rs": "\n",
            "crates/a/tests/net.rs": "\n", "crates/a/tests/other.rs": "\n",
            "crates/b/Cargo.toml": '[package]\nname = "b"\n', "crates/b/src/main.rs": "\n",
            "crates/c/Cargo.toml": '[package]\nname = "c"\n', "crates/c/src/lib.rs": "\n",
        }, "crates")
        rig.head = commit(rig.repo, {"crates/a/tests/net.rs": "//\n", "crates/b/src/main.rs": "//\n"}, "head")
        rig.drop(base=rig.base, head=rig.head, manifest={"kinds": ["docs"]})
        rig.warm_cache(rig.locks())
        shell = Shell([("-p one-a --lib", "x")], on_base=("x",))

        def process(argv, cwd, env, deadline):
            if "--list" in argv and "b" in argv:
                return runner.Process(0, b"")
            return shell(argv, cwd, env, deadline)

        content, _ = rig.here(process)
        self.assertEqual((content["steps"][0]["result"], content["steps"][0]["excused"]), ("pass", ["x"]))
        rest = [c[4:c.index("--no-fail-fast")] for c in shell.calls if "--skip" in c]
        self.assertEqual(rest, [["-p", "one-a", "--lib", "--test", "net"], ["-p", "b", "--bins"]])


class DiskTests(unittest.TestCase):
    def folder(self):
        folder = Path(tempfile.mkdtemp(prefix="check-disk-")).resolve()
        self.addCleanup(shutil.rmtree, folder, True)
        return folder

    def test_little_free_disk_ends_the_check_and_enough_does_not(self):
        folder = self.folder()
        for free, found in ((15 * GB - 1, runner.DISK_FULL), (15 * GB, None)):
            self.assertEqual(here.Disk([folder], free=lambda _, free=free: free).look(), found)

    def test_a_disk_that_fills_during_a_long_measure_ends_the_check(self):
        for tiny in (lambda path: path.write_bytes(b"x"), lambda path: path.mkdir()):
            folder = self.folder()
            for name in range(9):
                tiny(folder / str(name))
            left = iter([100 * GB, 100 * GB])
            with mock.patch.object(here, "LOOK_EVERY", 3, create=True):
                found = here.Disk([folder], free=lambda _, left=left: next(left, GB)).look()
            self.assertEqual(found, runner.DISK_FULL)

    def test_a_whole_build_without_a_base_is_not_counted_as_the_changes_own(self):
        for based, most in ((True, 1), (False, 2)):
            rig = Here(self).ready()
            if based:
                rig.warm(Shell(code=0))
            disks, real = [], here.Disk

            def noted(*args, disks=disks, real=real):
                disks.append(real(*args))
                return disks[-1]

            with mock.patch.object(here, "Disk", noted):
                rig.here()
            self.assertEqual([disk.most for disk in disks], [most * here.MOST_GROWN])

    def test_only_what_the_check_wrote_itself_counts(self):
        folder = self.folder()
        now = [0]
        disk = here.Disk([folder], free=lambda _: 100 * GB, most=64 * 1024, clock=lambda: now[0])
        (folder / "copied").write_bytes(b"x" * 200_000)
        disk.forgive(folder)
        self.assertIsNone(disk.look())
        (folder / "deep").mkdir()
        (folder / "deep/written").write_bytes(b"x" * 100_000)
        self.assertIsNone(disk.look())
        now[0] = here.MEASURE_S
        self.assertEqual(disk.look(), runner.TOO_BIG)

    def test_a_file_with_two_names_counts_once_and_a_link_leads_nowhere(self):
        folder, away = self.folder(), self.folder()
        (away / "big").write_bytes(b"x" * 500_000)
        (folder / "one").write_bytes(b"x" * 100_000)
        os.link(folder / "one", folder / "two")
        (folder / "away").symlink_to(away)
        self.assertLess(here.size_of(folder), 200_000)

    def test_a_check_that_writes_too_much_is_told_to_the_writer(self):
        rig = Here(self).ready()
        shell = Shell(code=0)

        def process(argv, cwd, env, deadline):
            if unboxed(argv)[0] == "/bin/bash":
                raise runner.Refused(runner.TOO_BIG, b"building\n")
            return shell(argv, cwd, env, deadline)

        content, _ = rig.here(process)
        self.assertEqual([(s["name"], s["result"]) for s in content["steps"]], [("full", "fail")])
        self.assertIn("building\n\nThe check wrote more than 25 GB", (rig.root / "job-1/out/full.log").read_text())

    def test_what_runs_on_this_mac_is_watched_and_limited(self):
        rig = Here(self).ready()
        shell, real = Shell(code=0), runner.run_process
        seen = []

        def process(argv, cwd, env, deadline, watch=None, limits=None):
            seen.append((watch is not None, limits is not None))
            inner = unboxed(argv)
            return (real if inner[0] == runner.GIT else shell)(inner, cwd, env, deadline)

        with mock.patch.object(runner, "run_process", process):
            here.check_here(rig.root / "job-1", rig.options)
            here.warm_here(rig.root / "job-1", rig.options)
        self.assertEqual(set(seen), {(True, True)})


class WarmTroubleTests(unittest.TestCase):
    def test_a_damaged_base_is_thrown_away_and_built_again_once(self):
        rig = Here(self).ready()
        shell = Shell(code=0)

        def process(argv, cwd, env, deadline):
            if "--no-run" in argv:
                (Path(env["CARGO_TARGET_DIR"]) / "built").write_text("base")
            return shell(argv, cwd, env, deadline)

        made, _ = rig.warm(process)
        kept = rig.options.warm / made["warm"]
        for harm in (lambda: (kept / "target/built").unlink(), lambda: (kept / "made.json").write_text("{")):
            harm()
            again, _ = rig.warm(process)
            self.assertEqual(again, {"warm": made["warm"], "made": True})
            self.assertEqual((kept / "target/built").read_text(), "base")
            self.assertFalse(rig.warm(process)[0]["made"])

    def test_a_damaged_base_that_cant_be_thrown_away_is_never_built_on(self):
        rig = Here(self).ready()
        made, _ = rig.warm(Shell(code=0))
        kept = rig.options.warm / made["warm"]
        (kept / "target/more").write_text("damage")
        real = shutil.rmtree

        def stays(path, *args, **more):
            if Path(path) == kept:
                raise PermissionError(errno.EPERM, "stays")
            return real(path, *args, **more)

        with mock.patch.object(here.shutil, "rmtree", stays), self.assertRaises(PermissionError):
            rig.warm(Shell(code=0))
        with mock.patch.object(here.Here, "copy_warm", side_effect=AssertionError("built on it")):
            content, _ = rig.here(Shell(code=0))
        self.assertEqual([(s["name"], s["result"]) for s in content["steps"]], [("full", "pass")])

    def test_a_base_that_breaks_under_a_check_is_not_the_changes_fault(self):
        def without_repo(kept):
            shutil.rmtree(kept / "repo")

        def without_git(kept):
            shutil.rmtree(kept / "repo/.git")

        def without_note(kept):
            (kept / "made.json").write_text("{}")

        for harm in (without_repo, without_git, without_note):
            rig = Here(self).ready()
            made, _ = rig.warm(Shell(code=0))
            harm(rig.options.warm / made["warm"])
            content, _ = rig.here()
            self.assertEqual([(s["name"], s["result"]) for s in content["steps"]], [("warm_damaged", "fail")])
            self.assertTrue((rig.root / "job-1/out/warm_damaged.log").read_text())

    def test_a_disk_that_fills_while_the_base_is_copied_is_not_a_damaged_base(self):
        rig = Here(self).ready()
        rig.warm(Shell(code=0))
        with mock.patch.object(here, "copy_tree", side_effect=OSError(errno.ENOSPC, "full")):
            content, _ = rig.here()
        self.assertEqual(content["steps"][0]["name"], "disk_full")


class ReasonTests(unittest.TestCase):
    def run_main(self, step, error, reached=True):
        entry = SimpleNamespace(pw_name="someone", pw_dir="home")
        said = io.StringIO()
        argv = [step, "--job", "folder", "--cache", "cache", "--warm", "warm", "--jobs", "2", "--home", "h",
                "--parent", "7", "--box", "b", "--mark", "m"]
        with mock.patch.object(here.pwd, "getpwuid", return_value=entry), \
                mock.patch.object(here.os, "geteuid", return_value=501), \
                mock.patch.object(runner, "follow"), mock.patch.object(here.signal, "signal"), \
                mock.patch.object(here, f"{step}_here", side_effect=error), \
                mock.patch.object(here, "reachable", return_value=reached), \
                redirect_stdout(io.StringIO()), redirect_stderr(said):
            code = here.main(argv)
        return code, said.getvalue().splitlines()

    def test_a_failed_fetch_says_what_happened_and_whether_the_registry_is_there(self):
        failed = runner.Refused("prefetch_failed", b"no such crate\n")
        self.assertEqual(self.run_main("fetch", failed), (1, ["no such crate", "prefetch_failed"]))
        self.assertEqual(self.run_main("fetch", failed, reached=False), (1, ["no such crate", "offline"]))
        self.assertEqual(self.run_main("fetch", runner.Deadline(), reached=False), (3, ["offline"]))

    def test_a_full_disk_is_never_taken_for_no_network(self):
        for error in (OSError(errno.ENOSPC, "full"), runner.Refused(runner.DISK_FULL)):
            for step in ("fetch", "warm"):
                self.assertEqual(self.run_main(step, error, reached=False)[1][-1], "disk_full")

    def test_the_macs_own_trouble_says_what_it_was(self):
        code, lines = self.run_main("check", OSError(errno.EIO, "bad block"))
        self.assertEqual((code, lines[-1]), (1, "runner_error"))
        self.assertIn("bad block", "\n".join(lines))

    def test_a_host_that_answers_nothing_is_out_of_reach(self):
        with mock.patch.object(here.socket, "create_connection", side_effect=OSError("no route")) as tried:
            self.assertFalse(here.reachable())
        self.assertEqual(tried.call_args.args[0], ("index.crates.io", 443))
        with mock.patch.object(here.socket, "create_connection"):
            self.assertTrue(here.reachable())


class SealTests(unittest.TestCase):
    def test_the_note_of_a_base_counts_its_files_and_bytes(self):
        folder = Path(tempfile.mkdtemp(prefix="check-seal-")).resolve()
        self.addCleanup(shutil.rmtree, folder, True)
        for part in ("repo", "target"):
            (folder / part).mkdir()
        (folder / "target/a").write_bytes(b"12345")
        here.seal(folder, "place")
        self.assertEqual(json.loads((folder / "made.json").read_text())["at"], "place")
        self.assertTrue(here.whole(folder))
        (folder / "target/a").write_bytes(b"1234")
        self.assertFalse(here.whole(folder))


if __name__ == "__main__":
    unittest.main()
