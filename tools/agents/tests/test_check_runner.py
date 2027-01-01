from __future__ import annotations

import io
import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import check_here as here
import check_runner as runner

GIT_ENV = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@example.com",
           "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@example.com",
           "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_SYSTEM": os.devnull}


def git(repo, *args):
    return subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True, text=True,
                          env=GIT_ENV, stdin=subprocess.DEVNULL, timeout=10).stdout.strip()


def commit(repo, files, message):
    for name, text in files.items():
        path = Path(repo) / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    git(repo, "add", "-A")
    parent = subprocess.run(["git", "-C", str(repo), "rev-parse", "--verify", "HEAD"],
                            capture_output=True, text=True, env=GIT_ENV, timeout=10)
    parents = ["-p", parent.stdout.strip()] if parent.returncode == 0 else []
    revision = git(repo, "commit-tree", git(repo, "write-tree"), *parents, "-m", message)
    git(repo, "update-ref", "HEAD", revision)
    return revision


class Fakes:
    def __init__(self, outputs=None):
        self.calls = []
        self.envs = []
        self.outputs = outputs or {}

    def __call__(self, argv, cwd, env, deadline):
        self.calls.append(list(argv))
        self.envs.append(dict(env))
        if argv[0] == "/usr/bin/git":
            return runner.run_process([here.own_git(), *argv[1:]], cwd, {**env, "PATH": os.environ["PATH"]}, deadline)
        key = Path(argv[0]).name
        if key == "cargo" and argv[1] == "vendor":
            vendor = argv[-1]
            return runner.Process(0, f'[source.vendored-sources]\ndirectory = "{vendor}"\n'.encode())
        if key == "bash":
            return runner.Process(self.outputs.get("bash", 0), b"checks ran\n")
        return runner.Process(self.outputs.get(key, 0), b"")


class Rig:
    def __init__(self, case, cargo_lock="lock-1\n"):
        self.tmp = Path(tempfile.mkdtemp(prefix="check-runner-test-"))
        case.addCleanup(lambda: subprocess.run(["rm", "-rf", str(self.tmp)]))
        self.repo = self.tmp / "repo"
        self.repo.mkdir()
        git(self.repo, "init", "-q", "-b", "main")
        self.base = commit(self.repo, {"Cargo.lock": cargo_lock, "tools/check.sh": "#!/bin/bash\nexit 0\n"}, "base")
        git(self.repo, "update-ref", "refs/remotes/origin/main", self.base)
        git(self.repo, "checkout", "-q", "-b", "feature")
        self.head = commit(self.repo, {"src.txt": "change\n"}, "head")
        self.root = self.tmp / "drop"
        self.cache = self.tmp / "cache"
        self.home = self.tmp / "home"
        for path in (self.root, self.cache, self.home):
            path.mkdir()
        self.cargo_lock = cargo_lock

    def locks(self, cargo=None):
        import hashlib
        digest = hashlib.sha256((cargo or self.cargo_lock).encode()).hexdigest()
        return {"cargo": digest, "pub": None}

    def warm_cache(self, locks):
        ready = self.cache / runner.lock_key(locks)
        (ready / "cargo-home").mkdir(parents=True)
        (ready / "cargo-home/config.toml").write_text("x")
        (ready / "locks.json").write_text(json.dumps(locks))
        return ready

    def drop(self, job="job-1", manifest=None, head=None, base=None, bundle_refs=None):
        head = head or self.head
        base = base or self.base
        folder = self.root / job
        (folder / "out").mkdir(parents=True)
        git(self.repo, "branch", "-f", "notchling-head", head)
        git(self.repo, "branch", "-f", "notchling-base", base)
        git(self.repo, "bundle", "create", str(folder / "code.bundle"),
            *(bundle_refs or ["notchling-head", "notchling-base"]))
        content = {"job": job, "sha": head, "base": base, "timeoutS": 60, "kinds": ["docs"],
                   "lock": self.locks(), "test": None}
        content.update(manifest or {})
        (folder / "check.json").write_text(json.dumps(content))
        return folder

    def run(self, job="job-1", process=None):
        process = process or Fakes()
        runner.run_job(job, self.root, self.cache, self.home, process)
        result = json.loads((self.root / job / "out/result.json").read_text())
        return result, process


class FenceTests(unittest.TestCase):
    def test_repro_no_ambient_reads(self):
        args = runner.fenced(["cargo"], "darwin", lambda path: True)
        self.assertIn("(deny default)", " ".join(args))

    def test_repro_evidence_names_its_test_and_keeps_only_the_tail(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fd = os.open(root, os.O_RDONLY)
            try:
                test = {"filter": "repro_issue_7", "package": "widget", "kind": "cargo"}
                check = runner.Check("job", root, fd, {"timeoutS": 1, "test": test}, root, root, root, None)
                check.step("repro_main", "fail", b"x" * runner.MAX_EVIDENCE + b"panicked", 0)
                evidence = json.loads((root / "repro_main.log").read_text())
                self.assertEqual((evidence["test"], evidence["package"], evidence["kind"]),
                                 ("repro_issue_7", "widget", "cargo"))
                self.assertEqual((evidence["step"], evidence["result"]), ("repro_main", "fail"))
                self.assertTrue(evidence["output"].endswith("panicked"))
                self.assertEqual(len(evidence["output"]), runner.MAX_EVIDENCE)
            finally:
                os.close(fd)

    def test_the_repo_and_its_git_folder_are_read_only_in_the_fence(self):
        with tempfile.TemporaryDirectory() as tmp:
            scratch = Path(tmp)
            repo = scratch / "repo"
            (repo / ".git").mkdir(parents=True)
            seen = {}

            def process(argv, cwd, env, deadline):
                seen["argv"] = argv
                seen["env"] = env
                return runner.Process(0, b"")

            home = scratch / "real-home"
            check = runner.Check("job", scratch, None, {"timeoutS": 5}, scratch, scratch, home, process)
            check.env["PUB_CACHE"] = str(scratch / "cache" / "pub")
            check.confined(["cargo", "test"])
            argv = seen["argv"]
            if argv[0] == runner.SANDBOX_EXEC:
                profile = argv[argv.index("-p") + 1]
                bound = {a.split("=", 1)[0]: a.split("=", 1)[1] for a in argv if "=" in a and a[:1] in "RW"}
                writable = {v for k, v in bound.items() if k.startswith("W")}
                self.assertIn('(allow file-read* file-write* (subpath (param "W0")))', profile)
            else:
                writable = {argv[i + 1] for i, a in enumerate(argv) if a == "--bind"}
            resolved = {str(Path(p).resolve()) for p in writable}
            self.assertNotIn(str(repo.resolve()), resolved)
            self.assertNotIn(str(scratch.resolve()), resolved)
            self.assertFalse(any(str((repo / ".git").resolve()).startswith(p) for p in resolved))
            self.assertIn(str((scratch / "target").resolve()), resolved)
            self.assertEqual(seen["env"]["TMPDIR"], str(scratch / "tmp"))

    def test_a_repro_test_runs_without_network_or_not_at_all(self):
        argv = ["cargo", "test"]
        mac = runner.fenced(argv, "darwin", lambda path: True)
        self.assertEqual(mac[0], runner.SANDBOX_EXEC)
        self.assertIn("(deny network*)", mac[mac.index("-p") + 1])
        self.assertEqual(mac[-2:], argv)
        linux = runner.fenced(argv, "linux", lambda path: True)
        self.assertEqual(linux[0], runner.BWRAP)
        self.assertIn("--unshare-all", linux)
        self.assertIn("--ro-bind", linux)
        self.assertEqual(linux[-2:], argv)
        for platform in ("darwin", "linux", "win32"):
            with self.assertRaises(runner.Refused):
                runner.fenced(argv, platform, lambda path: False)

    def test_a_cargo_repro_name_matches_the_folded_module_path(self):
        out = b"test cases::repro_7 ... FAILED\ntest other::repro_70 ... ok\ntest result: FAILED\n"
        self.assertEqual(runner.cargo_results(out, "repro_7"), [b"FAILED"])
        self.assertEqual(runner.cargo_results(out, "cases::repro_7"), [b"FAILED"])
        self.assertEqual(runner.cargo_results(out, "ases::repro_7"), [])
        self.assertEqual(runner.cargo_filter("repro_7"), ["repro_7"])
        self.assertEqual(runner.cargo_filter("cases::repro_7"), ["--exact", "cases::repro_7"])

    def test_every_repro_command_goes_through_the_fence(self):
        source = Path(runner.__file__).read_text()
        body = source[source.index("    def repro(self, kind, start):"):source.index("    def flutter_preface")]
        self.assertEqual(body.count("self.confined(["), 3)


class RunJobTests(unittest.TestCase):
    def test_bundle_clone_exposes_the_head_and_base_refs_and_the_check_runs_offline(self):
        rig = Rig(self)
        rig.drop()
        ready = rig.warm_cache(rig.locks())
        result, fakes = rig.run()
        self.assertEqual([s["result"] for s in result["steps"]], ["pass"])
        self.assertEqual(result["steps"][0]["name"], "docs")
        self.assertEqual(result["sha"], rig.head)
        script = [c for c in fakes.calls if c[0] == "/bin/bash"][0]
        self.assertEqual(script[2:], ["--changed", rig.base])
        env = fakes.envs[fakes.calls.index(script)]
        self.assertEqual(env["CARGO_NET_OFFLINE"], "true")
        self.assertEqual(env["NOTCHLING_CHECK_OFFLINE"], "1")
        self.assertEqual(env["PUB_CACHE"], str(ready / "pub"))
        self.assertTrue((rig.root / "job-1/out/docs.log").is_file())

    def test_cargo_uses_writable_scratch_with_the_prefetched_config_and_advisories(self):
        rig = Rig(self)
        rig.drop()
        ready = rig.warm_cache(rig.locks())
        advisories = ready / "cargo-home/advisory-dbs"
        (advisories / "rustsec").mkdir(parents=True)
        (advisories / "rustsec/advisory.toml").write_text("advisory")
        (advisories / "db.lock").write_text("prefetch lock")
        fakes = Fakes()

        def process(argv, cwd, env, deadline):
            if argv[0] == "/bin/bash":
                cargo_home = Path(env["CARGO_HOME"])
                self.assertEqual(cargo_home.parent, Path(env["TMPDIR"]))
                self.assertEqual((cargo_home / "config.toml").read_text(), "x")
                local_db = cargo_home / "advisory-dbs"
                self.assertEqual((local_db / "rustsec/advisory.toml").read_text(), "advisory")
                (cargo_home / ".package-cache").touch()
                (local_db / "db.lock").write_text("job lock")
            return fakes(argv, cwd, env, deadline)

        result, _ = rig.run(process=process)
        self.assertEqual(result["steps"][0]["result"], "pass")
        self.assertEqual((advisories / "db.lock").read_text(), "prefetch lock")
        self.assertFalse((ready / "cargo-home/.package-cache").exists())

    def test_a_failing_check_script_is_a_fail_step(self):
        rig = Rig(self)
        rig.drop(manifest={"kinds": ["full"]})
        rig.warm_cache(rig.locks())
        result, fakes = rig.run(process=Fakes({"bash": 1}))
        self.assertEqual(result["steps"][0]["result"], "fail")
        self.assertIn("--full", [c for c in fakes.calls if c[0] == "/bin/bash"][0])

    def test_a_moved_head_ref_is_head_moved(self):
        rig = Rig(self)
        rig.drop(manifest={"sha": rig.base})
        rig.warm_cache(rig.locks())
        result, _ = rig.run()
        self.assertEqual(result["steps"][0]["name"], "head_moved")
        self.assertEqual(result["steps"][0]["result"], "fail")

    def test_a_moved_base_ref_is_head_moved(self):
        rig = Rig(self)
        rig.drop(manifest={"base": rig.head})
        rig.warm_cache(rig.locks())
        result, _ = rig.run()
        self.assertEqual(result["steps"][0]["name"], "head_moved")

    def test_a_base_that_is_not_an_ancestor_is_head_moved(self):
        rig = Rig(self)
        git(rig.repo, "checkout", "-q", "main")
        other = commit(rig.repo, {"other.txt": "x\n"}, "other")
        rig.drop(base=other)
        rig.warm_cache(rig.locks())
        result, _ = rig.run()
        self.assertEqual(result["steps"][0]["name"], "head_moved")

    def test_a_lock_that_differs_from_the_manifest_needs_network(self):
        rig = Rig(self)
        rig.drop(manifest={"lock": rig.locks("lock-2\n")})
        rig.warm_cache(rig.locks("lock-2\n"))
        result, fakes = rig.run()
        self.assertEqual(result["steps"][0]["name"], "needs_network")
        self.assertFalse([c for c in fakes.calls if c[0] == "/bin/bash"])

    def test_a_missing_cache_for_the_lock_key_needs_network(self):
        rig = Rig(self)
        rig.drop()
        result, fakes = rig.run()
        self.assertEqual(result["steps"][0]["name"], "needs_network")
        self.assertFalse([c for c in fakes.calls if c[0] == "/bin/bash"])

    def test_a_deadline_during_a_step_is_a_timeout_and_result_json_is_written(self):
        rig = Rig(self)
        rig.drop()
        rig.warm_cache(rig.locks())

        def process(argv, cwd, env, deadline):
            if argv[0] == "/bin/bash":
                late = runner.Deadline()
                late.output = b"test hangs has been running\n"
                raise late
            return Fakes()(argv, cwd, env, deadline)

        result, _ = rig.run(process=process)
        self.assertEqual(result["steps"][0]["result"], "timeout")
        self.assertEqual(result["steps"][0]["name"], "docs")
        self.assertEqual((rig.root / "job-1/out/docs.log").read_text(), "test hangs has been running\n")

    def test_bad_manifests_are_refused(self):
        rig = Rig(self)
        rig.drop(manifest={"kinds": ["docs", "docs"]})
        with self.assertRaises(runner.Refused):
            rig.run()
        rig2 = Rig(self)
        rig2.drop(manifest={"timeoutS": 0})
        with self.assertRaises(runner.Refused):
            rig2.run()
        rig3 = Rig(self)
        rig3.drop(manifest={"kinds": ["repro_main"]})
        with self.assertRaises(runner.Refused):
            rig3.run()
        with self.assertRaises(runner.Refused):
            rig3.run(job="../x")

    def test_a_symlinked_check_json_is_refused(self):
        rig = Rig(self)
        folder = rig.drop()
        (folder / "check.json").unlink()
        (folder / "check.json").symlink_to(rig.repo / "Cargo.lock")
        with self.assertRaises(OSError):
            rig.run()


class ProcessTests(unittest.TestCase):
    def test_the_deadline_kills_the_whole_process_group(self):
        with tempfile.TemporaryDirectory() as tmp:
            pidfile = Path(tmp) / "pid"
            script = f"/bin/sleep 60 & echo $! > {pidfile}; echo test hangs has been running; wait"
            start = time.monotonic()
            with self.assertRaises(runner.Deadline) as late:
                runner.run_process(["/bin/sh", "-c", script], tmp, {"PATH": "/bin:/usr/bin"},
                                   time.monotonic() + 1.0)
            self.assertLess(time.monotonic() - start, 10)
            self.assertEqual(late.exception.output, b"test hangs has been running\n")
            pid = int(pidfile.read_text())
            end = time.monotonic() + 5
            while time.monotonic() < end:
                try:
                    os.kill(pid, 0)
                except ProcessLookupError:
                    break
                time.sleep(0.05)
            with self.assertRaises(ProcessLookupError):
                os.kill(pid, 0)

    def test_a_stop_kills_the_whole_process_group_and_is_not_a_timeout(self):
        with tempfile.TemporaryDirectory() as tmp:
            pidfile = Path(tmp) / "pid"
            script = f"/bin/sleep 60 & echo $! > {pidfile}; wait"
            previous = signal.signal(signal.SIGALRM, runner.on_stop)
            try:
                signal.setitimer(signal.ITIMER_REAL, 0.5)
                start = time.monotonic()
                with self.assertRaises(runner.Stopped):
                    runner.run_process(["/bin/sh", "-c", script], tmp,
                                       {"PATH": "/bin:/usr/bin"}, time.monotonic() + 30)
                self.assertLess(time.monotonic() - start, 10)
            finally:
                signal.setitimer(signal.ITIMER_REAL, 0)
                signal.signal(signal.SIGALRM, previous)
            pid = int(pidfile.read_text())
            end = time.monotonic() + 5
            while time.monotonic() < end:
                try:
                    os.kill(pid, 0)
                except ProcessLookupError:
                    break
                time.sleep(0.05)
            with self.assertRaises(ProcessLookupError):
                os.kill(pid, 0)

    def test_output_is_clipped(self):
        with tempfile.TemporaryDirectory() as tmp:
            result = runner.run_process(
                ["/bin/sh", "-c", "head -c 5000 /dev/zero | tr '\\0' a"], tmp,
                {"PATH": "/bin:/usr/bin"}, time.monotonic() + 10, max_output=100)
            self.assertTrue(result.output.endswith(b"[output truncated]\n"))
            self.assertLessEqual(len(result.output), 100 + 30)


class PrefetchTests(unittest.TestCase):
    def test_prefetch_backfills_pub_when_flutter_becomes_available(self):
        rig = Rig(self)
        git(rig.repo, "checkout", "-q", "main")
        newer = commit(rig.repo, {"apps/flutter/pubspec.lock": "pub-1\n"}, "add pub lock")
        git(rig.repo, "update-ref", "refs/remotes/origin/main", newer)
        with mock.patch.object(runner.shutil, "which", return_value=None):
            ready = runner.prefetch(rig.repo, rig.cache, rig.home, Fakes())
        self.assertFalse((ready / "pub").exists())
        config = ready / "cargo-home/config.toml"
        config.write_text("original config")
        fakes = Fakes()
        with mock.patch.object(runner.shutil, "which", return_value="/opt/flutter"):
            self.assertEqual(runner.prefetch(rig.repo, rig.cache, rig.home, fakes), ready)
            self.assertEqual(runner.prefetch(rig.repo, rig.cache, rig.home, fakes), ready)
        self.assertEqual(fakes.calls.count(["flutter", "pub", "get", "--enforce-lockfile"]), 1)
        self.assertTrue((ready / "pub").is_dir())
        self.assertEqual(config.read_text(), "original config")

    def test_prefetch_keys_the_cache_by_the_lock_hash_and_reuses_it(self):
        rig = Rig(self)
        fakes = Fakes()
        first = runner.prefetch(rig.repo, rig.cache, rig.home, fakes)
        self.assertEqual(first, rig.cache / runner.lock_key(rig.locks()))
        self.assertEqual(json.loads((first / "locks.json").read_text()), rig.locks())
        config = (first / "cargo-home/config.toml").read_text()
        self.assertIn(str(first), config)
        names = [(Path(c[0]).name, c[1]) for c in fakes.calls if c[0] != "/usr/bin/git"]
        self.assertEqual(names, [("cargo", "vendor"), ("cargo", "deny")])
        vendor = [c for c in fakes.calls if c[:2] == ["cargo", "vendor"]][0]
        self.assertIn("--locked", vendor)
        again = Fakes()
        self.assertEqual(runner.prefetch(rig.repo, rig.cache, rig.home, again), first)
        self.assertFalse([c for c in again.calls if c[0] != "/usr/bin/git"])

    def test_a_changed_lockfile_gets_a_different_key(self):
        rig = Rig(self)
        first = runner.prefetch(rig.repo, rig.cache, rig.home, Fakes())
        git(rig.repo, "checkout", "-q", "main")
        newer = commit(rig.repo, {"Cargo.lock": "lock-9\n"}, "bump")
        git(rig.repo, "update-ref", "refs/remotes/origin/main", newer)
        second = runner.prefetch(rig.repo, rig.cache, rig.home, Fakes())
        self.assertNotEqual(first, second)
        self.assertEqual(second.name, runner.lock_key(rig.locks("lock-9\n")))

    def test_a_failing_fetch_leaves_no_cache_entry(self):
        rig = Rig(self)
        with self.assertRaises(runner.Refused):
            runner.prefetch(rig.repo, rig.cache, rig.home, Fakes({"cargo": 1}))
        self.assertEqual([p for p in rig.cache.iterdir() if not p.name.startswith(".")], [])


class MainTests(unittest.TestCase):
    def run_main(self, argv, user, uid):
        entry = SimpleNamespace(pw_name=user, pw_dir="/tmp")
        err = io.StringIO()
        with mock.patch.object(runner.pwd, "getpwuid", return_value=entry), \
                mock.patch.object(runner.os, "geteuid", return_value=uid), \
                mock.patch.object(runner, "prefetch", return_value=Path("/x")) as prefetch, \
                mock.patch.object(runner, "run_job") as job, \
                redirect_stderr(err), redirect_stdout(io.StringIO()):
            code = runner.main(argv)
        return code, prefetch, job

    def test_prefetch_refuses_root_and_the_runner_user(self):
        for user, uid in (("root", 0), ("notchling-agent", 501)):
            code, prefetch, job = self.run_main(["--prefetch", "/repo"], user, uid)
            self.assertEqual(code, 1)
            prefetch.assert_not_called()
            job.assert_not_called()

    def test_prefetch_runs_as_the_node_user(self):
        code, prefetch, job = self.run_main(["--prefetch", "/repo"], "operator", 501)
        self.assertEqual(code, 0)
        prefetch.assert_called_once()
        job.assert_not_called()

    def test_a_job_runs_only_as_the_runner_user(self):
        code, _, job = self.run_main(["job-1"], "operator", 501)
        self.assertEqual(code, 1)
        job.assert_not_called()
        code, _, job = self.run_main(["job-1"], "notchling-agent", 502)
        self.assertEqual(code, 0)
        job.assert_called_once()

    def test_a_job_and_prefetch_together_are_refused(self):
        code, prefetch, job = self.run_main(["job-1", "--prefetch", "/repo"], "operator", 501)
        self.assertEqual(code, 1)
        prefetch.assert_not_called()
        job.assert_not_called()


class ScratchTests(unittest.TestCase):
    def test_the_scratch_folder_is_made_under_tmpdir(self):
        with tempfile.TemporaryDirectory() as base:
            with mock.patch.dict(os.environ, {"TMPDIR": base}), mock.patch.object(tempfile, "tempdir", None):
                with runner.scratch_folder() as made:
                    self.assertEqual(Path(made).resolve().parent, Path(base).resolve())
                    self.assertTrue(Path(made).name.startswith("notchling-check-"))
                    self.assertTrue(Path(made).is_dir())
            self.assertFalse(Path(made).exists())


if __name__ == "__main__":
    unittest.main()
