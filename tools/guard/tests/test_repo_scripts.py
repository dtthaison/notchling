import re
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]


def git(*args, cwd=ROOT):
    return subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, check=True).stdout


class RegenDriverTests(unittest.TestCase):
    def test_every_golden_file_a_generator_writes_is_marked_for_the_regen_driver(self):
        files = [
            f
            for f in git("ls-files").splitlines()
            if re.search(r"^crates/\w+/tests/golden/|/src/golden/|^crates/work/tests/fixtures/checks/.*/scorecard\.json$", f)
            or re.search(r"^crates/\w+/src/\w+/golden/", f)
        ]
        files += ["docs/agent-paths.md", "docs/log-kinds.md", "docs/provider-matrix.md", "crates/protocol/src/generated.rs"]
        files = [f for f in files if (ROOT / f).is_file()]
        self.assertGreater(len(files), 20)
        for line in git("check-attr", "merge", "--", *files).splitlines():
            self.assertTrue(line.endswith(": regen"), f"not merge=regen: {line}")

    def test_the_generated_words_merge_line_by_line(self):
        files = git("ls-files", "--", "crates/locale/src/generated").splitlines()
        self.assertTrue(files)
        for line in git("check-attr", "merge", "--", *files).splitlines():
            self.assertTrue(line.endswith(": unspecified"), f"a merge driver is set: {line}")

    def test_every_regen_pattern_matches_a_tracked_file(self):
        text = (ROOT / ".gitattributes").read_text(encoding="utf-8")
        patterns = re.findall(r"^(\S+)\s+merge=regen$", text, re.M)
        self.assertTrue(patterns)
        for pattern in patterns:
            self.assertTrue(git("ls-files", "--", pattern).split(), f"{pattern} matches no file")

    def test_setup_registers_the_driver_that_exists(self):
        setup = (ROOT / "tools/setup-git.sh").read_text(encoding="utf-8")
        self.assertIn("merge.regen.driver", setup)
        self.assertIn("tools/git-merge-regen.sh", setup)
        self.assertTrue((ROOT / "tools/git-merge-regen.sh").is_file())

    def test_the_driver_keeps_our_side_marks_a_regen_as_pending_and_leaves_the_file_conflicted(self):
        with tempfile.TemporaryDirectory() as tmp:
            git("init", "-q", cwd=tmp)
            ours = Path(tmp) / "ours.txt"
            ours.write_text("ours\n", encoding="utf-8")
            done = subprocess.run(
                ["sh", str(ROOT / "tools/git-merge-regen.sh"), "base", str(ours), "theirs", "docs/x.md"],
                cwd=tmp,
                capture_output=True,
                text=True,
            )
            self.assertEqual(done.returncode, 1)
            self.assertIn("regen-all.sh", done.stderr)
            self.assertEqual(ours.read_text(encoding="utf-8"), "ours\n")
            self.assertTrue((Path(tmp) / ".git" / "regen-pending").is_file())

    def test_regen_all_has_a_check_mode(self):
        self.assertIn("--check", (ROOT / "tools/regen-all.sh").read_text(encoding="utf-8"))


class RegenScriptTests(unittest.TestCase):
    def test_every_test_binary_it_names_exists(self):
        text = (ROOT / "tools/regen-all.sh").read_text(encoding="utf-8")
        found = re.findall(r"-p notchling-(\w+) --test (\w+)", text)
        self.assertTrue(found)
        for crate, binary in found:
            tests = ROOT / "crates" / crate / "tests"
            self.assertTrue(
                (tests / f"{binary}.rs").is_file() or (tests / binary / "main.rs").is_file(),
                f"{crate}: no test binary {binary}",
            )

    def test_a_folded_test_is_picked_by_module_inside_the_all_binary(self):
        text = (ROOT / "tools/regen-all.sh").read_text(encoding="utf-8")
        for crate, module in re.findall(r"-p notchling-(\w+) --test all -- (\w+)::", text):
            tests = ROOT / "crates" / crate / "tests" / "all"
            self.assertTrue(
                (tests / f"{module}.rs").is_file() or (tests / module / "mod.rs").is_file(),
                f"{crate}: no module {module}",
            )

    def test_every_lib_test_it_names_is_in_that_crate(self):
        text = (ROOT / "tools/regen-all.sh").read_text(encoding="utf-8")
        found = [(crate, name) for crate, names in re.findall(r"-p notchling-(\w+) --lib -- ([^\n]+)", text)
                 for name in names.split() if "::" not in name]
        self.assertTrue(found)
        for crate, name in found:
            sources = (ROOT / "crates" / crate / "src").rglob("*.rs")
            self.assertTrue(any(f"fn {name}(" in f.read_text(encoding="utf-8") for f in sources), f"{crate}: no test {name}")


class ReleaseProfileTests(unittest.TestCase):
    def test_release_builds_keep_function_names_for_crash_logs(self):
        text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
        profile = text[text.index("[profile.release]"):]
        self.assertIn('strip = "debuginfo"', profile)
        self.assertNotIn("strip = true", profile)


if __name__ == "__main__":
    unittest.main()
