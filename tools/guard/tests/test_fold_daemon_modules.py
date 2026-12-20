import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))

import fold_daemon_modules as fd  # noqa: E402


def write(root: Path, rel: str, text: str = ""):
    p = root / rel
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text, encoding="utf-8")


NAMES = [
    "lib.rs", "main.rs", "bots_a.rs", "bots_b.rs", "bots_c.rs", "bots_d.rs", "bots_e_tests.rs",
    "ask_a.rs", "ask_b.rs", "solo_x.rs", "plain.rs", "bots_data", "bots_notes.txt",
]


class Plan(unittest.TestCase):
    def test_area_needs_five_entries(self):
        self.assertEqual(fd.chosen_areas(NAMES), ["bots"])
        self.assertEqual(fd.chosen_areas(NAMES, min_files=2), ["ask", "bots"])

    def test_lib_main_and_unprefixed_stay(self):
        self.assertEqual(fd.area_of("plain"), None)
        self.assertEqual(fd.moves_for(["lib.rs", "main.rs", "bots_lib.rs"], "bots"), [("bots_lib.rs", "bots/lib.rs")])

    def test_moves_files_and_folders(self):
        moves = dict(fd.moves_for(NAMES, "bots"))
        self.assertEqual(moves["bots_a.rs"], "bots/a.rs")
        self.assertEqual(moves["bots_e_tests.rs"], "bots/e_tests.rs")
        self.assertEqual(moves["bots_data"], "bots/data")
        self.assertNotIn("bots_notes.txt", moves)
        self.assertNotIn("ask_a.rs", moves)

    def test_list_file_name_is_reserved(self):
        names = ["bots_modules.rs"]
        problems = fd.check_moves(names, "bots", fd.moves_for(names, "bots"))
        self.assertTrue(problems)

    def test_existing_folder_is_refused(self):
        self.assertTrue(fd.check_moves(["bots"], "bots", []))


class Lib(unittest.TestCase):
    LIB = (
        "#![allow(x)]\n"
        "pub mod ask_a;\n"
        "pub mod bots_a;\n"
        "#[cfg(test)]\n"
        "mod bots_a_tests;\n"
        "mod bots_b;\n"
        "pub(crate) mod bots_nightly;\n"
        "mod other;\n"
    )

    def test_declarations_move_to_the_list_file(self):
        lib, listing = fd.fold_lib(self.LIB, "bots", {"a", "a_tests", "b", "nightly"}, {"nightly"})
        self.assertEqual(
            lib,
            "#![allow(x)]\npub mod ask_a;\n"
            '#[path = "bots/modules.rs"]\nmod bots_modules;\npub use bots_modules::*;\n'
            "mod other;\n",
        )
        self.assertEqual(
            listing,
            '#[path = "a.rs"]\npub mod bots_a;\n'
            '#[cfg(test)]\n#[path = "a_tests.rs"]\npub(crate) mod bots_a_tests;\n'
            '#[path = "b.rs"]\npub(crate) mod bots_b;\n'
            '#[path = "nightly/mod.rs"]\npub(crate) mod bots_nightly;\n',
        )

    def test_private_only_area_does_not_export_publicly(self):
        lib, _ = fd.fold_lib("mod bots_a;\n#[cfg(test)]\npub mod bots_b;\n", "bots", {"a", "b"})
        self.assertIn("\nuse bots_modules::*;\n", lib)
        self.assertNotIn("pub use", lib)

    def test_other_areas_are_left_alone(self):
        lib, listing = fd.fold_lib("pub mod ask_a;\n", "bots", {"a"})
        self.assertEqual((lib, listing), ("pub mod ask_a;\n", ""))


class Literals(unittest.TestCase):
    MOVES = [("bots_a.rs", "bots/a.rs"), ("bots_a_tests.rs", "bots/a_tests.rs"), ("bots_data", "bots/data")]

    def test_path_attribute_follows_the_moved_file(self):
        text = '#[path = "bots_a_tests.rs"]\nmod tests;\n'
        out = fd.rewrite_literals(text, fd.SRC, fd.SRC + "/bots", self.MOVES)
        self.assertEqual(out, '#[path = "a_tests.rs"]\nmod tests;\n')

    def test_include_gets_one_more_level(self):
        text = 'const X: &str = include_str!("../../engine/tests/fixtures/x.json");\n'
        out = fd.rewrite_literals(text, fd.SRC, fd.SRC + "/bots", self.MOVES)
        self.assertEqual(out, 'const X: &str = include_str!("../../../engine/tests/fixtures/x.json");\n')

    def test_include_of_a_moved_folder(self):
        text = 'include_str!("bots_data/one.txt")'
        out = fd.rewrite_literals(text, fd.SRC, fd.SRC + "/bots", self.MOVES)
        self.assertEqual(out, 'include_str!("data/one.txt")')

    def test_a_file_that_stays_follows_a_moved_target(self):
        text = '#[path = "bots_a.rs"]\nmod a;\n'
        out = fd.rewrite_literals(text, fd.SRC, fd.SRC, self.MOVES)
        self.assertEqual(out, '#[path = "bots/a.rs"]\nmod a;\n')

    def test_unmoved_literal_is_untouched(self):
        text = '#[path = "other.rs"]\nmod o;\n'
        self.assertEqual(fd.rewrite_literals(text, fd.SRC, fd.SRC, self.MOVES), text)


class Refs(unittest.TestCase):
    MOVES = [("bots_a.rs", "bots/a.rs"), ("checks_nightly", "checks/nightly")]

    def test_file_and_folder_names_in_text(self):
        text = "see crates/notchlingd/src/bots_a.rs and notchlingd/src/checks_nightly/x.rs, not notchlingd/src/bots_b.rs"
        self.assertEqual(
            fd.rewrite_refs(text, self.MOVES),
            "see crates/notchlingd/src/bots/a.rs and notchlingd/src/checks/nightly/x.rs, not notchlingd/src/bots_b.rs",
        )

    def test_baseline_paths_move_and_stay_sorted(self):
        data = {"entries": ["R|crates/notchlingd/src/zzz.rs|t", "R|crates/notchlingd/src/bots_a.rs|t", "R|crates/app/x.rs|t"]}
        out = json.loads(fd.rewrite_baseline(json.dumps(data), self.MOVES))
        self.assertEqual(
            out["entries"],
            ["R|crates/app/x.rs|t", "R|crates/notchlingd/src/bots/a.rs|t", "R|crates/notchlingd/src/zzz.rs|t"],
        )


class Apply(unittest.TestCase):
    def test_apply_in_a_scratch_repo(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            subprocess.run(["git", "-C", tmp, "init", "-q"], check=True)
            src = "crates/notchlingd/src"
            write(root, f"{src}/lib.rs", "pub mod bots_a;\nmod bots_b;\nmod keep;\n")
            write(root, f"{src}/bots_a.rs", '#[path = "bots_a_tests.rs"]\nmod tests;\n')
            write(root, f"{src}/bots_a_tests.rs", "")
            for n in ("b", "c", "d"):
                write(root, f"{src}/bots_{n}.rs", "")
            write(root, f"{src}/keep.rs", "")
            subprocess.run(["git", "-C", tmp, "add", "-A"], check=True)
            self.assertTrue(fd.apply_area(root, "bots", False))
            self.assertTrue((root / src / "bots/a_tests.rs").is_file())
            self.assertFalse((root / src / "bots_a.rs").exists())
            self.assertIn('#[path = "a_tests.rs"]', (root / src / "bots/a.rs").read_text())
            self.assertIn('#[path = "a.rs"]\npub mod bots_a;', (root / src / "bots/modules.rs").read_text())
            self.assertEqual(
                (root / src / "lib.rs").read_text(),
                '#[path = "bots/modules.rs"]\nmod bots_modules;\npub use bots_modules::*;\nmod keep;\n',
            )


if __name__ == "__main__":
    unittest.main()
