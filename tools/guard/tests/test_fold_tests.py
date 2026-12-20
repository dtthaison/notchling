import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))

import fold_tests as ft  # noqa: E402


def write(root: Path, rel: str, text: str = ""):
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text, encoding="utf-8")


class FoldTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        t = "crates/demo/tests"
        write(self.root, f"{t}/a.rs", "mod common;\n\n#[test]\nfn one() { common::x(); }\n")
        write(self.root, f"{t}/b.rs", "#![cfg(unix)]\nmod common;\nconst S: &str = include_str!(\"fixtures/s.txt\");\n#[test]\nfn two() {}\n")
        write(self.root, f"{t}/c.rs", "#[path = \"rows/mod.rs\"]\nmod rows;\nconst U: &str = include_str!(\"../../other/x.json\");\nfn f() { crate::g(); }\n")
        write(self.root, f"{t}/common/mod.rs", "pub fn x() {}\n")
        write(self.root, f"{t}/rows/mod.rs", "pub fn r() {}\n")
        write(self.root, f"{t}/fixtures/s.txt", "s")
        write(self.root, f"{t}/wide/main.rs", "#[macro_use]\nmod run;\n")
        write(self.root, f"{t}/wide/run.rs", "")
        write(self.root, f"{t}/lonely.rs", "#[test]\nfn keep() {}\n")
        write(self.root, "docs/notes.md", "see crates/demo/tests/a.rs and crates/demo/tests/common/mod.rs and crates/other/tests/a.rs\n")
        write(self.root, "tools/guard/lint-baseline.json", json.dumps({"_comment": "x", "entries": [
            "LINT-X|crates/demo/tests/a.rs|line", "LINT-X|crates/demo/tests/common/mod.rs|line", "LINT-X|crates/other/tests/a.rs|line"]}))
        self.t = self.root / t

    def tearDown(self):
        self.tmp.cleanup()

    def fold(self, **kw):
        return ft.fold(self.root, "demo", keep=kw.get("keep", ()), name="all")

    def test_files_move_under_the_binary_and_main_lists_them(self):
        r = self.fold(keep=("lonely.rs",))
        self.assertEqual(sorted(p.name for p in self.t.glob("*.rs")), ["lonely.rs"])
        main = (self.t / "all/main.rs").read_text()
        self.assertEqual(main, "mod common;\nmod a;\nmod b;\nmod c;\nmod wide;\n")
        self.assertEqual(r["hoisted"], ["common"])
        self.assertTrue((self.t / "all/a.rs").is_file())

    def test_common_is_declared_once_and_imported(self):
        self.fold(keep=("lonely.rs",))
        self.assertIn("use crate::common;", (self.t / "all/a.rs").read_text())
        self.assertNotIn("mod common;", (self.t / "all/b.rs").read_text())
        self.assertTrue((self.t / "all/common/mod.rs").is_file())
        self.assertFalse((self.t / "common").exists())

    def test_inner_attributes_stay_on_top(self):
        self.fold(keep=("lonely.rs",))
        self.assertTrue((self.t / "all/b.rs").read_text().startswith("#![cfg(unix)]\n"))

    def test_relative_includes_gain_a_level(self):
        self.fold(keep=("lonely.rs",))
        self.assertIn('include_str!("../fixtures/s.txt")', (self.t / "all/b.rs").read_text())
        self.assertIn('include_str!("../../../other/x.json")', (self.t / "all/c.rs").read_text())
        self.assertTrue((self.t / "fixtures/s.txt").is_file())

    def test_path_modules_move_with_their_folder(self):
        self.fold(keep=("lonely.rs",))
        self.assertIn('#[path = "rows/mod.rs"]', (self.t / "all/c.rs").read_text())
        self.assertTrue((self.t / "all/rows/mod.rs").is_file())

    def test_crate_paths_name_the_module(self):
        self.fold(keep=("lonely.rs",))
        self.assertIn("crate::c::g()", (self.t / "all/c.rs").read_text())

    def test_a_folder_with_its_own_main_becomes_a_module(self):
        self.fold(keep=("lonely.rs",))
        self.assertTrue((self.t / "all/wide/mod.rs").is_file())
        self.assertTrue((self.t / "all/wide/run.rs").is_file())
        self.assertFalse((self.t / "all/wide/main.rs").exists())

    def test_baseline_and_docs_follow_the_move(self):
        self.fold(keep=("lonely.rs",))
        entries = json.loads((self.root / "tools/guard/lint-baseline.json").read_text())["entries"]
        self.assertIn("LINT-X|crates/demo/tests/all/a.rs|line", entries)
        self.assertIn("LINT-X|crates/demo/tests/all/common/mod.rs|line", entries)
        self.assertIn("LINT-X|crates/other/tests/a.rs|line", entries)

    def test_globals_move_to_their_own_binary_with_one_lock(self):
        write(self.root, "crates/demo/tests/g.rs", "use std::sync::Mutex;\n\nstatic SERIAL: Mutex<()> = Mutex::new(());\n\n#[test]\nfn counts() {\n    let _s = SERIAL.lock().unwrap();\n}\n\n#[test]\nfn bare() {\n    assert!(true);\n}\n")
        self.fold(keep=("lonely.rs",))
        ft.split_globals(self.root, "demo", ["g.rs"])
        g = (self.t / "globals/g.rs").read_text()
        self.assertNotIn("static SERIAL", g)
        self.assertNotIn("use std::sync::Mutex", g)
        self.assertIn("crate::SERIAL.lock()", g)
        self.assertEqual(g.count("crate::SERIAL.lock()"), 2)
        main = (self.t / "globals/main.rs").read_text()
        self.assertIn("pub static SERIAL: Mutex<()>", main)
        self.assertIn("mod g;", main)
        self.assertNotIn("mod g;", (self.t / "all/main.rs").read_text())
        self.assertFalse((self.t / "all/g.rs").exists())

    def test_nothing_to_fold_is_a_no_op(self):
        for p in list(self.t.glob("*.rs")):
            p.unlink()
        for d in ("wide",):
            for f in (self.t / d).iterdir():
                f.unlink()
            (self.t / d).rmdir()
        r = self.fold()
        self.assertEqual(r["moved"], [])
        self.assertFalse((self.t / "all").exists())

    def test_refuses_to_overwrite_an_existing_binary(self):
        (self.t / "all").mkdir()
        with self.assertRaises(SystemExit):
            self.fold()


if __name__ == "__main__":
    unittest.main()
