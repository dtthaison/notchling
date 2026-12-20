import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]


class RegenScriptTests(unittest.TestCase):
    def test_every_test_binary_it_names_exists(self):
        text = (ROOT / "tools/regen-generated.sh").read_text(encoding="utf-8")
        found = re.findall(r"-p notchling-(\w+) --test (\w+)", text)
        self.assertTrue(found)
        for crate, binary in found:
            tests = ROOT / "crates" / crate / "tests"
            self.assertTrue(
                (tests / f"{binary}.rs").is_file() or (tests / binary / "main.rs").is_file(),
                f"{crate}: no test binary {binary}",
            )

    def test_a_folded_test_is_picked_by_module_inside_the_all_binary(self):
        text = (ROOT / "tools/regen-generated.sh").read_text(encoding="utf-8")
        for crate, module in re.findall(r"-p notchling-(\w+) --test all -- (\w+)::", text):
            tests = ROOT / "crates" / crate / "tests" / "all"
            self.assertTrue(
                (tests / f"{module}.rs").is_file() or (tests / module / "mod.rs").is_file(),
                f"{crate}: no module {module}",
            )


class ReleaseProfileTests(unittest.TestCase):
    def test_release_builds_keep_function_names_for_crash_logs(self):
        text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
        profile = text[text.index("[profile.release]"):]
        self.assertIn('strip = "debuginfo"', profile)
        self.assertNotIn("strip = true", profile)


if __name__ == "__main__":
    unittest.main()
