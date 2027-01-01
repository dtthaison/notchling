import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import scope

ROOT = Path(__file__).resolve().parents[3]
WORKSPACE = "/w"
SUITE_READ = re.compile(r'(?:\b(?:ROOT|REPO)|parents\[3\])((?: / "[^"]+")+)')

CRATES = {
    "notchling-kit": [],
    "notchling-locale": [],
    "notchling-events": [],
    "notchling-engine": ["notchling-locale", "notchling-events"],
    "notchling-app": ["notchling-engine", "notchling-kit", "serde"],
    "notchling-notchlingd-core": ["notchling-engine"],
    "notchling-notchlingd-bots": ["notchling-notchlingd-core"],
    "notchling-notchlingd": ["notchling-notchlingd-bots", "notchling-app"],
    "notchling-embed": ["notchling-engine"],
    "notchling-transcript": [],
}
DAEMON = ["notchling-notchlingd", "notchling-notchlingd-bots", "notchling-notchlingd-core"]
DIRS = {name: "crates/" + name.split("-", 1)[1] for name in CRATES}


def metadata():
    packages = []
    for name, deps in CRATES.items():
        packages.append(
            {
                "id": name + " 0.1.0",
                "name": name,
                "manifest_path": "%s/%s/Cargo.toml" % (WORKSPACE, DIRS[name]),
                "dependencies": [{"name": d, "kind": None} for d in deps],
            }
        )
    packages.append(
        {"id": "serde 1.0.0", "name": "serde", "manifest_path": "/registry/serde/Cargo.toml", "dependencies": []}
    )
    return {"workspace_root": WORKSPACE, "workspace_members": [p["id"] for p in packages[:-1]], "packages": packages}


class PlanTests(unittest.TestCase):
    def plan(self, *files):
        return scope.plan(list(files), metadata())

    def test_files_that_cannot_affect_rust_skip_the_run(self):
        for files in (
            ["README.md"],
            ["docs/notes/ci.md", "docs/local/x.html"],
            ["apps/flutter/lib/main.dart"],
            [".github/workflows/phone.yml", "tools/guard/guard/lint.py"],
            [".claude/skills/a/SKILL.md", "AGENTS.md", "changes/7.md"],
        ):
            self.assertEqual(self.plan(*files), (False, scope.FULL), files)

    def test_an_empty_diff_runs_everything(self):
        self.assertEqual(self.plan(), (True, scope.FULL))

    def test_one_crate_runs_with_the_crates_that_depend_on_it(self):
        self.assertEqual(self.plan("crates/kit/src/a.rs"), (True, ["notchling-app", "notchling-kit", "notchling-notchlingd"]))
        self.assertEqual(self.plan("crates/notchlingd/src/a.rs"), (True, ["notchling-notchlingd"]))
        self.assertEqual(
            self.plan("crates/locale/src/a.rs"),
            (True, ["notchling-app", "notchling-embed", "notchling-engine", "notchling-locale", *DAEMON]),
        )

    def test_crates_are_unioned_and_docs_beside_them_do_not_matter(self):
        run, packages = self.plan("crates/kit/src/a.rs", "crates/embed/src/b.rs", "docs/x.md")
        self.assertTrue(run)
        self.assertEqual(packages, ["notchling-app", "notchling-embed", "notchling-kit", "notchling-notchlingd"])

    def test_workspace_wide_files_run_the_whole_workspace(self):
        for path in (
            "Cargo.lock",
            "Cargo.toml",
            "rust-toolchain.toml",
            "deny.toml",
            ".cargo/config.toml",
            ".github/workflows/rust.yml",
            "protocol/agentconsole.v1.schema.json",
            "locales/en/app.ftl",
            "vendor/gpui/src/lib.rs",
            "tools/ci/scope.py",
            "crates/app/Cargo.toml",
            "tools/foo/Cargo.toml",
            "crates/AGENTS.md",
            "crates/newcrate/src/lib.rs",
        ):
            self.assertEqual(self.plan(path, "crates/kit/src/a.rs"), (True, scope.FULL), path)

    def test_files_a_test_reads_belong_to_the_crate_that_reads_them(self):
        self.assertEqual(self.plan("assets/brand/menubarTemplate.png"), (True, ["notchling-app", "notchling-kit", "notchling-notchlingd"]))
        self.assertIn("notchling-locale", self.plan("tools/locale/tests/fixtures/tree/a.ftl")[1])
        self.assertIn("notchling-embed", self.plan("tools/embed-eval/data/x.json")[1])
        self.assertIn("notchling-transcript", self.plan("crates/engine/tests/fixtures/queue/x.jsonl")[1])

    def test_a_reader_missing_from_the_workspace_runs_everything(self):
        self.assertEqual(self.plan("docs/agent-paths.md"), (True, ["notchling-notchlingd"]))
        self.assertEqual(self.plan("tools/guard/zones.json"), (True, ["notchling-app", "notchling-embed", "notchling-engine", *DAEMON]))
        self.assertEqual(self.plan("tools/bots/replay/notchling.json"), (True, ["notchling-notchlingd", "notchling-notchlingd-bots"]))
        self.assertEqual(self.plan("crates/notchlingd/tests/fixtures/hook/a.json"), (True, DAEMON))
        meta = metadata()
        meta["packages"] = [p for p in meta["packages"] if p["name"] != "notchling-events"]
        meta["workspace_members"] = [m for m in meta["workspace_members"] if m != "notchling-events 0.1.0"]
        self.assertEqual(scope.plan(["docs/log-kinds.md"], meta), (True, scope.FULL))

    def test_nested_package_directories_pick_the_deepest(self):
        meta = metadata()
        meta["packages"].append(
            {"id": "inner 0.1.0", "name": "inner", "manifest_path": WORKSPACE + "/crates/kit/inner/Cargo.toml", "dependencies": []}
        )
        meta["workspace_members"].append("inner 0.1.0")
        self.assertEqual(scope.plan(["crates/kit/inner/src/a.rs"], meta), (True, ["inner"]))

    def test_cargo_args(self):
        self.assertEqual(scope.cargo_args(scope.FULL), "--workspace")
        self.assertEqual(scope.cargo_args(["a", "b"]), "-p a -p b")
        self.assertTrue(scope.valid_args("--workspace"))
        self.assertTrue(scope.valid_args("-p notchling-app -p notchling_kit"))
        for bad in ("", "-p", "-p a;rm", "-p a b", "--workspace -p a", "-p $(x)"):
            self.assertFalse(scope.valid_args(bad), bad)


class CheckTests(unittest.TestCase):
    def crates(self, *files):
        found = scope.check(list(files), metadata())
        return found["crates"], found["wide"]

    def test_a_crate_is_checked_with_the_crates_that_use_it_directly(self):
        self.assertEqual(self.crates("crates/kit/src/a.rs"), (["notchling-app", "notchling-kit"], False))
        self.assertEqual(self.crates("crates/engine/src/a.rs", "docs/x.md"),
                         (["notchling-app", "notchling-embed", "notchling-engine", "notchling-notchlingd-core"], False))
        self.assertEqual(self.crates("docs/x.md", "tools/guard/guard/lint.py"), ([], False))

    def test_it_never_names_a_crate_the_pull_request_run_leaves_out(self):
        for path in ("crates/events/src/a.rs", "assets/brand/a.png", "crates/engine/tests/fixtures/a.json",
                     "tools/guard/zones.json", "tools/bots/replay/notchling.json", "docs/log-kinds.md"):
            crates, wide = self.crates(path)
            run, packages = scope.plan([path], metadata())
            self.assertEqual((run, wide), (True, False), path)
            self.assertTrue(crates and set(crates) <= set(packages), path)

    def test_a_file_that_touches_everything_still_names_the_crates_it_can(self):
        kit = ["notchling-app", "notchling-kit"]
        self.assertEqual(self.crates("Cargo.lock"), ([], True))
        self.assertEqual(self.crates("Cargo.lock", "crates/kit/src/a.rs"), (kit, True))
        self.assertEqual(self.crates("crates/kit/Cargo.toml"), (kit, True))
        self.assertEqual(self.crates("crates/newcrate/src/lib.rs"), ([], True))
        self.assertEqual(self.crates("locales/en/app.ftl", "crates/embed/src/a.rs"), (["notchling-embed"], True))

    def test_a_tool_is_checked_by_the_suite_beside_it_or_the_suites_that_name_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            for name, text in (("one/tests/test_a.py", 'run("lane.sh")'), ("two/tests/deep/test_b.py", "x = 1"),
                               ("try_it/tests/test_c.py", ""), ("plain/export.py", "")):
                file = Path(tmp, "tools", name)
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text(text)
            for files, wanted in (
                (["tools/two/a.py", "tools/one/b/c.py"], ["one", "two"]),
                (["tools/lane.sh"], ["one"]),
                (["tools/try-it.sh"], ["try_it"]),
                (["tools/lane.md", "tools/plain/export.py", "tools/other.sh", "crates/two/a.rs", "tools"], []),
            ):
                self.assertEqual(scope.suites_of(files, tmp), wanted, files)
            self.assertEqual(scope.suites_of(["tools/a.py"], Path(tmp, "tools")), [])

    def test_a_file_outside_tools_is_checked_by_the_suites_that_read_it(self):
        for path, wanted in (
            (".github/workflows/release.yml", ["agents", "guard", "release"]),
            (".notchling/checks.json", ["ci", "guard"]),
            ("crates/bridge/src/hub.rs", ["ci", "guard", "protocol"]),
            ("crates/work/src/checks/check_box.sb", ["agents", "ci", "guard"]),
            ("crates/kit/src/a.rs", ["ci", "guard"]),
            ("docs/goals.md", ["agents", "guard"]),
            ("locales/en/mac/inbox.ftl", ["guard", "locale"]),
            ("protocol/fixtures/a.json", ["guard", "protocol"]),
            ("README.md", ["guard"]),
        ):
            self.assertEqual(scope.suites_of([path], ROOT), wanted, path)
        self.assertEqual(scope.suites_of([], ROOT), [])

    def test_every_file_a_suite_reads_outside_tools_is_named(self):
        found, missed = 0, []
        for test in sorted((ROOT / "tools").glob("*/tests/**/*.py")):
            suite = test.relative_to(ROOT / "tools").parts[0]
            for read in SUITE_READ.finditer(test.read_text()):
                path = "/".join(re.findall('"([^"]+)"', read.group(1)))
                if path.partition("/")[0] == "tools" or not (ROOT / path).exists():
                    continue
                found += 1
                inside = path + "/x" if (ROOT / path).is_dir() else path
                if suite not in scope.suites_of([inside], ROOT):
                    missed.append("%s reads %s" % (suite, path))
        self.assertGreater(found, 20)
        self.assertEqual(missed, [], "add these to scope.SUITE_READERS")

    def test_the_answer_says_whether_every_crate_is_in_it(self):
        names, dirs = scope.workspace(metadata())
        files = [f"{folder}/src/a.rs" for folder in dirs]
        self.assertEqual(scope.check(files, metadata())["crates"], sorted(names))
        self.assertTrue(scope.check(files, metadata())["all"])
        self.assertFalse(scope.check(["Cargo.lock"], metadata())["all"])

    def test_the_answer_is_one_line_and_an_empty_change_has_none(self):
        with tempfile.TemporaryDirectory() as tmp:
            meta, files = os.path.join(tmp, "meta.json"), os.path.join(tmp, "files")
            with open(meta, "w") as fh:
                json.dump(metadata(), fh)
            for text, code in (("crates/kit/src/a.rs\ntools/ci/scope.py\n", 0), ("", 1)):
                with open(files, "w") as fh:
                    fh.write(text)
                done = subprocess.run([sys.executable, "-I", str(ROOT / "tools/ci/scope.py"), "--check", "--files-from",
                                       files, "--metadata", meta], cwd=ROOT, capture_output=True, text=True, timeout=30)
                self.assertEqual(done.returncode, code, done.stderr)
                lines = done.stdout.splitlines()
                wanted = {"crates": ["notchling-app", "notchling-kit"], "suites": ["ci", "guard"], "wide": True,
                          "all": False}
                self.assertEqual([json.loads(line) for line in lines], [] if code else [wanted])


class DecideTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.meta = os.path.join(self.tmp.name, "meta.json")
        with open(self.meta, "w") as fh:
            json.dump(metadata(), fh)

    def files(self, text):
        path = os.path.join(self.tmp.name, "files")
        with open(path, "wb") as fh:
            fh.write(text)
        return path

    def test_a_push_always_runs_the_whole_workspace(self):
        self.assertEqual(scope.decide("push", "HEAD^1", None, None)[:2], (True, scope.FULL))
        self.assertEqual(scope.decide("", "HEAD^1", None, None)[:2], (True, scope.FULL))
        self.assertEqual(scope.decide("merge_group", "HEAD^1", None, None)[:2], (True, scope.FULL))

    def test_only_a_pull_request_skips_macos_and_windows(self):
        for event in ("push", "merge_group", ""):
            self.assertEqual(scope.systems(event, True, "HEAD^1", None)[0], scope.SYSTEMS, event)
        self.assertEqual(scope.systems("pull_request", False, "x", None)[0], ["ubuntu-latest"])
        self.assertEqual(scope.systems("pull_request", True, "x", os.path.join(self.tmp.name, "missing"))[0],
                         scope.SYSTEMS)

    def test_a_pull_request_with_macos_system_code_runs_macos(self):
        plain = self.files(b"crates/engine/src/a.rs\ndocs/x.md\n")
        self.assertEqual(scope.systems("pull_request", True, "x", plain, lambda p: ["fn a() {}"]),
                         (["ubuntu-latest"], "Linux only"))
        mac = self.files(b"crates/kit/src/a.rs\ncrates/app/src/mac/tray.rs\n")
        self.assertEqual(scope.systems("pull_request", True, "x", mac, lambda p: []),
                         (["macos-latest", "ubuntu-latest"], "macOS too: crates/app/src/mac/tray.rs"))

    def test_a_pull_request_with_unix_or_windows_code_runs_windows(self):
        files = self.files(b"crates/engine/src/a.rs\n")
        self.assertEqual(scope.systems("pull_request", True, "x", files, lambda p: ["use std::os::unix::fs;"]),
                         (["ubuntu-latest", "windows-latest"], "Windows too: crates/engine/src/a.rs"))
        self.assertEqual(scope.systems("pull_request", True, "x", files, lambda p: ["#[cfg(windows)]"]),
                         (["macos-latest", "ubuntu-latest", "windows-latest"],
                          "macOS too: crates/engine/src/a.rs; Windows too: crates/engine/src/a.rs"))
        build = self.files(b"Cargo.lock\n")
        self.assertEqual(scope.systems("pull_request", True, "x", build, lambda p: [])[0], scope.SYSTEMS)

    def test_an_empty_pull_request_diff_runs_macos(self):
        self.assertEqual(scope.systems("pull_request", True, "x", self.files(b""), lambda p: [])[0],
                         ["macos-latest", "ubuntu-latest"])

    def test_old_and_new_file_text_are_both_read(self):
        git = shutil.which("git")
        if not git:
            self.skipTest("no git")
        repo = os.path.join(self.tmp.name, "repo")
        os.mkdir(repo)
        env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_SYSTEM="/dev/null",
                   GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t")

        def g(*args):
            subprocess.run([git, "-C", repo, *args], check=True, capture_output=True, env=env)

        g("init", "-q", "-b", "main")
        Path(repo, "gone.rs").write_text("#[cfg(unix)]\nfn a() {}\n")
        Path(repo, "kept.rs").write_text("fn b() {}\n")
        g("add", "-A")
        g("commit", "-q", "-m", "base")
        os.remove(os.path.join(repo, "gone.rs"))
        Path(repo, "kept.rs").write_text("use gpui::App;\n")
        g("add", "-A")
        g("commit", "-q", "-m", "pr")
        cwd = os.getcwd()
        os.chdir(repo)
        try:
            texts = scope.git_texts("HEAD^1")
            self.assertEqual(texts("gone.rs"), ["#[cfg(unix)]\nfn a() {}\n"])
            self.assertEqual(texts("kept.rs"), ["use gpui::App;\n", "fn b() {}\n"])
            self.assertEqual(scope.systems("pull_request", True, "HEAD^1", None),
                             (["macos-latest", "ubuntu-latest", "windows-latest"],
                              "macOS too: gone.rs; Windows too: gone.rs"))
            self.assertIsNone(scope.file_text("HEAD", "gone.rs"))
            with self.assertRaises(RuntimeError):
                scope.file_text("no-such-rev", "kept.rs")
            files = self.files(b"kept.rs\n")
            self.assertEqual(scope.systems("pull_request", True, "no-such-rev", files),
                             (scope.SYSTEMS, "macOS and Windows too: unsure (RuntimeError)"))
        finally:
            os.chdir(cwd)

    def test_nul_and_newline_lists_are_read(self):
        a = scope.decide("pull_request", "x", self.files(b"crates/kit/src/a.rs\0docs/a.md\0"), self.meta)
        b = scope.decide("pull_request", "x", self.files(b"crates/kit/src/a.rs\ndocs/a.md\n"), self.meta)
        self.assertEqual(a[:2], b[:2])
        self.assertEqual(a[1], ["notchling-app", "notchling-kit", "notchling-notchlingd"])

    def test_any_failure_runs_the_whole_workspace(self):
        bad = os.path.join(self.tmp.name, "bad.json")
        with open(bad, "w") as fh:
            fh.write("not json")
        run, packages, why = scope.decide("pull_request", "x", self.files(b"crates/kit/a.rs\n"), bad)
        self.assertEqual((run, packages), (True, scope.FULL))
        self.assertIn("unsure", why)
        run, packages, _ = scope.decide("pull_request", "x", os.path.join(self.tmp.name, "missing"), self.meta)
        self.assertEqual((run, packages), (True, scope.FULL))

    def test_main_prints_the_two_outputs(self):
        out = subprocess.run(
            ["python3", str(ROOT / "tools/ci/scope.py"), "--event", "pull_request",
             "--files-from", self.files(b"docs/a.md\n"), "--metadata", self.meta],
            check=True, capture_output=True, text=True,
        ).stdout
        self.assertEqual(out.splitlines(), ["run=false", "args=--workspace", 'systems=["ubuntu-latest"]'])
        out = subprocess.run(
            ["python3", str(ROOT / "tools/ci/scope.py"), "--event", "pull_request",
             "--files-from", self.files(b"crates/kit/a.rs\n"), "--metadata", self.meta, "--base", "HEAD"],
            check=True, capture_output=True, text=True, cwd=ROOT,
        ).stdout
        self.assertEqual(out.splitlines(), ["run=true", "args=-p notchling-app -p notchling-kit -p notchling-notchlingd",
                                            'systems=["ubuntu-latest"]'])
        out = subprocess.run(
            ["python3", str(ROOT / "tools/ci/scope.py"), "--event", "merge_group",
             "--files-from", self.files(b"docs/a.md\n"), "--metadata", self.meta],
            check=True, capture_output=True, text=True,
        ).stdout
        self.assertEqual(out.splitlines(), ["run=true", "args=--workspace",
                                            'systems=["macos-latest","ubuntu-latest","windows-latest"]'])

    def test_git_diff_reads_the_merge_commits_first_parent(self):
        git = shutil.which("git")
        if not git:
            self.skipTest("no git")
        repo = os.path.join(self.tmp.name, "repo")
        os.mkdir(repo)
        env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_SYSTEM="/dev/null",
                   GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t")

        def g(*args):
            subprocess.run([git, "-C", repo, *args], check=True, capture_output=True, env=env)

        g("init", "-q", "-b", "main")
        Path(repo, "a.txt").write_text("1")
        g("add", "-A")
        g("commit", "-q", "-m", "base")
        g("checkout", "-q", "-b", "pr")
        os.makedirs(os.path.join(repo, "docs"))
        Path(repo, "docs/new name.md").write_text("x")
        g("add", "-A")
        g("commit", "-q", "-m", "pr")
        g("checkout", "-q", "main")
        Path(repo, "b.txt").write_text("2")
        g("add", "-A")
        g("commit", "-q", "-m", "main moves")
        g("merge", "-q", "--no-ff", "-m", "merge", "pr")
        cwd = os.getcwd()
        os.chdir(repo)
        try:
            self.assertEqual(scope.changed_files("HEAD^1"), ["docs/new name.md"])
        finally:
            os.chdir(cwd)


class MacosTests(unittest.TestCase):
    def test_build_files_app_code_and_assets_run_macos(self):
        for path in ("crates/platform/src/watch.rs", "crates/app/src/mac/vault_prompts.rs", "vendor/gpui/src/a.rs",
                     "Cargo.lock", "rust-toolchain.toml", "crates/engine/Cargo.toml", "crates/engine/build.rs",
                     ".cargo/config.toml", "crates/app/src/chat/view/row_menu.rs", "crates/app/tests/render.rs",
                     "locales/en/a.ftl", "assets/icons/a.svg", ".github/workflows/rust.yml"):
            self.assertEqual(scope.macos_reason(["docs/a.md", path]), path)

    def test_system_specific_code_runs_macos(self):
        for text in ('#[cfg(target_os = "macos")]', "#[cfg(unix)]", "#[cfg(windows)]", "use gpui::App;"):
            self.assertEqual(scope.macos_reason(["crates/notchlingd-core/src/hook.rs"], lambda p: [text]),
                             "crates/notchlingd-core/src/hook.rs", text)
        self.assertIsNone(scope.macos_reason(["docs/a.md"], lambda p: ["gpui"]))

    def test_portable_code_stays_on_linux(self):
        self.assertIsNone(scope.macos_reason([
            "crates/engine/src/a.rs", "crates/notchlingd/src/ops.rs", "protocol/schema.json",
            "tools/ci/scope.py", ".config/nextest.toml", "README.md",
        ], lambda p: ["fn a() {}"]))


class WindowsTests(unittest.TestCase):
    def test_build_files_and_system_code_run_windows(self):
        for path in ("Cargo.lock", "crates/engine/Cargo.toml", "vendor/gpui/src/a.rs", "crates/engine/build.rs"):
            self.assertEqual(scope.windows_reason(["docs/a.md", path]), path)
        for text in ("#[cfg(windows)]", 'cfg(target_os = "windows")', "std::os::windows::ffi", "std::os::unix::fs",
                     "#[cfg(unix)]"):
            self.assertEqual(scope.windows_reason(["crates/engine/src/a.rs"], lambda p: [text]),
                             "crates/engine/src/a.rs", text)

    def test_every_form_of_a_system_condition_matches(self):
        for text in ("if cfg!(windows) {", "if cfg!(unix) {", "#[cfg(not(windows))]", "#[cfg(all(unix, test))]",
                     "#[cfg(any(windows, target_os = \"linux\"))]", "#[cfg_attr(windows, allow(dead_code))]",
                     "#[cfg(\n    all(\n        test,\n        unix\n    )\n)]", '#[cfg(target_family = "windows")]',
                     '#[cfg(target_os="windows")]', '#[cfg(target_os = "windows")]'):
            self.assertTrue(scope.windows_text(text), text)
            self.assertTrue(scope.macos_text(text), text)
        self.assertTrue(scope.windows_text("use std::os::unix::fs;"))

    def test_system_words_outside_a_condition_do_not_match(self):
        for text in ("mod unix_paths;", "let windows = 2;", '#[cfg(test)]\nfn a() { let unix = "windows"; }',
                     "fn cfg_unix() {}", "#[cfg(feature = \"unixy\")]"):
            self.assertFalse(scope.windows_text(text), text)
            self.assertFalse(scope.macos_text(text), text)
        self.assertFalse(scope.windows_text('#[cfg(target_os = "macos")]\nuse gpui::App;'))

    def test_mac_only_code_stays_off_windows(self):
        self.assertIsNone(scope.windows_reason(
            ["crates/app/src/chat/view/row_menu.rs", "locales/en/a.ftl", ".github/workflows/rust.yml"],
            lambda p: ['#[cfg(target_os = "macos")]', "use gpui::App;"]))


def owner_closure(meta, names):
    by_name, _ = scope.workspace(meta)
    return scope.reverse_closure(by_name, names)


READ = re.compile(r'(?P<lead>include_(?:str|bytes)!\(\s*|#\[path = |")(?P<path>(?:\.\./)+[^"]+)"')


class RealTreeTests(unittest.TestCase):
    def setUp(self):
        cargo = shutil.which("cargo") or str(Path.home() / ".cargo/bin/cargo")
        if not os.path.exists(cargo):
            self.skipTest("no cargo")
        out = subprocess.run(
            [cargo, "metadata", "--no-deps", "--format-version", "1"],
            cwd=ROOT, capture_output=True, text=True,
        )
        if out.returncode != 0:
            self.skipTest("cargo metadata failed")
        self.meta = json.loads(out.stdout)

    def test_every_file_a_crate_reads_outside_its_own_folder_scopes_to_that_crate(self):
        by_name, dirs = scope.workspace(self.meta)
        root = Path(self.meta["workspace_root"]).resolve()
        found = 0
        missed = []
        for src in sorted((root / "crates").rglob("*.rs")):
            rel = src.relative_to(root).as_posix()
            crate = scope.package_of(rel, dirs)
            if crate is None:
                continue
            crate_dir = root / [d for d, n in dirs.items() if n == crate][0]
            for m in READ.finditer(src.read_text(errors="replace")):
                base = src.parent if m.group("lead") != '"' else crate_dir
                target = (base / m.group("path")).resolve()
                if m.group("lead") == '"' and not target.exists():
                    target = (src.parent / m.group("path")).resolve()
                if not target.exists():
                    continue
                try:
                    inside = target.relative_to(root).as_posix()
                except ValueError:
                    continue
                if inside == "." or scope.package_of(inside, dirs) == crate:
                    continue
                if target.is_dir():
                    inside += "/x"
                found += 1
                plan_run, packages = scope.plan([inside], self.meta)
                if not plan_run or (packages is not scope.FULL and crate not in packages):
                    missed.append("%s reads %s" % (rel, inside))
        self.assertGreater(found, 5)
        self.assertEqual(missed, [], "add these to scope.READERS or scope.OWNERS")

    def test_files_with_system_conditions_in_every_form_match(self):
        for path in ("crates/agent/src/mcp/launch.rs", "crates/agent/src/rules.rs",
                     "crates/cluster/src/grant_files.rs", "crates/cluster/src/login_files.rs",
                     "crates/local-api/src/testutil.rs", "crates/notchlingd-core/src/install/ops.rs",
                     "crates/notchlingd-bots/src/bots/ops_tests.rs", "crates/app/src/checks/view.rs",
                     "crates/engine/src/organizations/folders.rs"):
            text = (ROOT / path).read_text()
            self.assertTrue(scope.windows_text(text), path)
            self.assertTrue(scope.macos_text(text), path)

    def test_every_crate_is_a_package_directory(self):
        _, dirs = scope.workspace(self.meta)
        for d in dirs:
            self.assertTrue(d.startswith("crates/"), d)
        listed = {p.name for p in (ROOT / "crates").iterdir() if (p / "Cargo.toml").exists()}
        self.assertEqual(listed, {d.split("/", 1)[1] for d in dirs})


if __name__ == "__main__":
    unittest.main()
