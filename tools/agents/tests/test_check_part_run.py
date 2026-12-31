from __future__ import annotations

import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

import check_here as here
import check_runner as runner

from . import test_check_here as rigs
from .test_check_runner import commit, git

TOOLS = "/Library/Developer/CommandLineTools"


class Scoped(rigs.Shell):
    def __init__(self, *args, part=None, says=None, scoped=0, base_code=None, **more):
        super().__init__(*args, **more)
        self.says = says if says is not None else json.dumps(part)
        self.scoped = scoped
        self.base_code = base_code
        self.asked = []

    def __call__(self, argv, cwd, env, deadline):
        inner = rigs.unboxed(argv)
        if "--check" in inner:
            self.asked.append((inner, Path(inner[2]).read_text(), git(cwd, "rev-parse", "HEAD")))
            return runner.Process(self.scoped, self.says.encode())
        done = super().__call__(argv, cwd, env, deadline)
        exact = inner[:2] == ["cargo", "test"] and "--exact" in inner and "--skip" not in inner
        return runner.Process(self.base_code, done.output) if exact and self.base_code is not None else done


def part_of(*crates, suites=(), wide=False):
    return {"crates": list(crates), "suites": list(suites), "wide": wide}


class Parted(rigs.Here):
    def __init__(self, case, script="echo $NOTCHLING_CHECK_TESTS\n", scope="the base's rule\n"):
        super().__init__(case)
        git(self.repo, "checkout", "-q", "main")
        files = {"tools/check.sh": script}
        if scope:
            files["tools/ci/scope.py"] = scope
        self.base = commit(self.repo, files, "rule")
        self.head = commit(self.repo, {"tools/ci/scope.py": "the change's rule\n"}, "change")
        self.ready()

    def step(self, process, job="job-1"):
        if job != "job-1":
            self.drop(job=job, manifest=rigs.FULL)
        content, _ = self.here(process, job)
        return content["steps"][0], (self.root / job / "out/full.log").read_text()


def env_of(shell):
    return shell.envs[[c[0] for c in shell.calls].index("/bin/bash")]


def tests_of(shell):
    return [c for c in shell.calls if c[:2] == ["cargo", "test"]]


def runner_of(config):
    name, _, value = config.partition("=")
    return name, json.loads(value)


class PartTests(unittest.TestCase):
    def test_a_full_check_runs_the_tests_of_the_crates_the_base_names_and_says_so(self):
        rig, shell = Parted(self), Scoped(code=0, part=part_of("nl-a", "nl_b", suites=["ci", "try_build"]))
        step, log = rig.step(shell)
        self.assertEqual((step["result"], step["part"]), ("pass", {"crates": ["nl-a", "nl_b"], "wide": False}))
        [(argv, rule, head)] = shell.asked
        self.assertEqual((rule, head), ("the base's rule\n", rig.head))
        self.assertEqual((argv[1], argv[3:]), ("-I", ["--check", "--base", rig.base]))
        env = env_of(shell)
        name, only = runner_of(env["NOTCHLING_CHECK_TESTS"])
        self.assertEqual((name, only[0], only[2:]), ("target.'cfg(all())'.runner", "/bin/sh", ["nl-a", "nl_b", "--"]))
        self.assertEqual(env["NOTCHLING_CHECK_SUITES"], "ci try_build")
        self.assertIn("The tests of 2 crates ran here: nl-a, nl_b. GitHub runs the whole suite.\n", log)

    def test_a_change_without_a_crate_runs_no_crates_tests(self):
        shell = Scoped(code=0, part=part_of())
        step, log = Parted(self).step(shell)
        self.assertEqual(step["part"], {"crates": [], "wide": False})
        env = env_of(shell)
        self.assertEqual((env["NOTCHLING_CHECK_TESTS"], env["NOTCHLING_CHECK_SUITES"]), ("0", "0"))
        self.assertIn("No crate's tests ran here. GitHub runs the whole suite.\n", log)

    def test_a_change_that_touches_every_crate_says_what_only_github_covers(self):
        step, log = Parted(self).step(Scoped(code=0, part=part_of("nl-a", wide=True)))
        self.assertTrue(step["part"]["wide"])
        self.assertIn("The tests of 1 crate ran here: nl-a. GitHub runs the whole suite.\n"
                      "This change can affect every crate: only GitHub tests the others.\n", log)

    def test_everything_runs_when_nothing_can_say_what_the_change_touches(self):
        part = part_of("nl-a")
        wrong = ["", "[]", "noise", json.dumps({"crates": ["a"]}), json.dumps(part_of("a b")),
                 json.dumps(part_of("-a")), json.dumps(part_of("a", suites=["../x"])), json.dumps(part_of(1)),
                 json.dumps(part_of(wide="yes"))]
        tried = [(Parted(self, script="cargo test\n"), Scoped(code=0, part=part)),
                 (Parted(self, scope=None), Scoped(code=0, part=part)),
                 (Parted(self), Scoped(code=0, part=part, scoped=1)),
                 *((Parted(self), Scoped(code=0, says=says)) for says in wrong)]
        for rig, process in tried:
            step, log = rig.step(process)
            self.assertEqual((step["result"], step.get("part")), ("pass", None), process.says)
            self.assertNotIn("NOTCHLING_CHECK_TESTS", env_of(process))
            self.assertNotIn("GitHub", log)

    def test_the_base_and_the_rest_run_with_the_build_of_the_whole_workspace(self):
        shell = Scoped([("-p nl-a --test all", "x")], on_base=("x",), part=part_of("nl-a", "nl-b"))
        step, log = Parted(self).step(shell)
        self.assertEqual((step["result"], step["excused"]), ("pass", ["x"]), log)
        found = []
        for argv in tests_of(SimpleNamespace(calls=map(rigs.unboxed, shell.boxes))):
            at = argv.index("--config")
            found.append((argv[2:at], runner_of(argv[at + 1])[1][2:-1], argv[at + 2:]))
        plain = ["--offline", "--locked"]
        rest = ["--workspace", "--no-fail-fast", "--"]
        self.assertEqual(found, [(plain, ["nl-a"], ["--workspace", "--test", "all", "--", "--exact", "x"]),
                                 (plain, ["nl-a", "nl-b"], [*rest, "--list", "--format", "terse"]),
                                 (plain, ["nl-a", "nl-b"], [*rest, "--exact", "--skip", "x"])])

    def test_only_the_tests_of_a_named_crate_start(self):
        with tempfile.TemporaryDirectory(prefix="nl only ") as folder:
            script = Path(folder) / "only.sh"
            script.write_text(runner.ONLY)
            for crate, said in (("nl-a", "ran two words\n"), ("nl", ""), ("nl-a nl-b", ""), ("--", ""), (None, "")):
                env = {"PATH": "/usr/bin:/bin"}
                if crate:
                    env["CARGO_PKG_NAME"] = crate
                done = subprocess.run(["/bin/sh", str(script), "nl-a", "nl-b", "--", "/bin/echo", "ran", "two words"],
                                      env=env, capture_output=True, text=True, timeout=10)
                self.assertEqual((done.returncode, done.stdout, done.stderr), (0, said, ""), crate)


class KnownTests(unittest.TestCase):
    failed = [("-p nl-a --lib", "x"), ("-p nl-a --lib", "y")]

    def shell(self, failed=None, on_base=("x", "y"), **more):
        return Scoped(self.failed if failed is None else failed, on_base=on_base, part=part_of("nl-a"), **more)

    def on_base(self, shell):
        return [c for c in tests_of(shell) if "--exact" in c and "--skip" not in c]

    def kept(self, rig):
        return sorted(rig.options.known.iterdir()) if rig.options.known.is_dir() else []

    def test_a_second_attempt_does_not_run_the_base_again(self):
        rig, first, second = Parted(self), self.shell(), self.shell()
        self.assertEqual(rig.step(first)[0]["excused"], ["x", "y"])
        step, log = rig.step(second, "job-2")
        self.assertEqual((step["result"], step["excused"]), ("pass", ["x", "y"]))
        self.assertEqual((len(self.on_base(first)), len(self.on_base(second))), (1, 0))
        self.assertIn("\nx\ny\n", log)
        self.assertEqual(len([c for c in tests_of(second) if "--skip" in c]), 1)
        self.assertEqual(len(self.kept(rig)), 1)
        known = rig.options.known
        for argv in [*first.boxes, *second.boxes]:
            for path in rigs.grants(argv, "W"):
                self.assertFalse(known.is_relative_to(path) or path.is_relative_to(known))

    def test_another_set_another_base_or_another_runner_asks_the_base_again(self):
        rig = Parted(self)
        rig.step(self.shell())
        other = self.shell(self.failed[:1])
        rig.step(other, "job-2")
        self.assertEqual(len(self.on_base(other)), 1)
        rig.box.write_text(rigs.RULES + "\n")
        newer = self.shell()
        rig.step(newer, "job-3")
        self.assertEqual(len(self.on_base(newer)), 1)
        rig.base = commit(rig.repo, {"tools/check.sh": "true $NOTCHLING_CHECK_TESTS\n"}, "next base")
        rig.head = commit(rig.repo, {"b.txt": "b\n"}, "next change")
        later = self.shell()
        rig.step(later, "job-4")
        self.assertEqual(len(self.on_base(later)), 1)
        self.assertEqual(len(self.kept(rig)), 4)

    def test_a_base_that_gave_no_clear_answer_is_not_kept(self):
        rig = Parted(self)
        step, _ = rig.step(self.shell(base_code=1))
        self.assertEqual(step["result"], "fail")
        self.assertEqual(self.kept(rig), [])

    def test_a_kept_answer_that_is_damaged_or_a_link_is_asked_again(self):
        rig = Parted(self)
        rig.step(self.shell())
        [file] = self.kept(rig)
        good, away = file.read_bytes(), rig.tmp / "away"
        away.write_bytes(good)
        texts = ["{", "[]", json.dumps({"-p nl-a --lib": ["z"]}), json.dumps({"--lib": ["x"]}), None]
        for n, text in enumerate(texts):
            file.unlink()
            if text is None:
                file.symlink_to(away)
            else:
                file.write_text(text)
            shell = self.shell()
            rig.step(shell, f"job-{n + 2}")
            self.assertEqual(len(self.on_base(shell)), 1, text)
            self.assertEqual((file.read_bytes(), file.is_symlink(), away.read_bytes()), (good, False, good))

    def test_only_the_newest_answers_stay(self):
        rig = Parted(self)
        rig.options.known.mkdir()
        for n in range(here.MOST_KNOWN + 5):
            old = rig.options.known / f"{n}.json"
            old.write_text("{}")
            os.utime(old, (n, n))
        rig.step(self.shell())
        names = [file.name for file in self.kept(rig)]
        self.assertEqual(len(names), here.MOST_KNOWN)
        self.assertNotIn("5.json", names)
        self.assertIn(f"{here.MOST_KNOWN + 4}.json", names)

    def test_the_whole_list_stays_in_the_log(self):
        names = [f"{'n' * 90}_{n}" for n in range(runner.MOST_NAMED)]
        failed = [("-p nl-a --lib", name) for name in names]
        step, log = Parted(self).step(self.shell(failed, on_base=names))
        self.assertEqual((step["result"], step["excused"]), ("pass", names))
        self.assertIn("\nAlso fails without this change:\n" + "\n".join(names) + "\n", log)

    def test_two_thousand_names_or_200_kb_is_the_most(self):
        with tempfile.TemporaryDirectory() as folder:
            at = runner.open_job(Path(folder))
            self.addCleanup(os.close, at)
            for count, size, good in ((2000, 100, True), (2001, 20, False), (1000, 200, True), (1001, 200, False)):
                lines = "".join(f"--lib\t{str(n).zfill(size)}\n" for n in range(count))
                (Path(folder) / "failed.tsv").write_text(lines)
                self.assertEqual(runner.named_tests(at, "failed.tsv") is not None, good, (count, size))


class GitTests(unittest.TestCase):
    def test_the_real_git_comes_first_and_no_job_may_write_there(self):
        rig, shell, seen = rigs.Here(self).ready(), rigs.Shell(code=0), []

        def process(argv, cwd, env, deadline):
            if rigs.unboxed(argv)[0] == "/bin/bash":
                first = Path(env["PATH"].split(":")[0])
                seen.append((os.listdir(first), os.readlink(first / "git"), first))
            return shell(argv, cwd, env, deadline)

        with mock.patch.object(here, "developer_folder", return_value=TOOLS):
            rig.here(process)
        [(names, to, first)] = seen
        self.assertEqual((names, to), (["git"], f"{TOOLS}/usr/bin/git"))
        box = next(argv for argv in shell.boxes if rigs.unboxed(argv)[0] == "/bin/bash")
        self.assertTrue(any(first.is_relative_to(path) for path in rigs.grants(box, "R")))
        self.assertFalse(any(first.is_relative_to(path) for path in rigs.grants(box, "W")))
