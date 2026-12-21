from __future__ import annotations

import io
import unittest
from contextlib import redirect_stderr, redirect_stdout

import gen
from tests.helpers import Workdir


class EngineWordsTests(unittest.TestCase):
    def setUp(self):
        self.work = Workdir()
        self.work.copy_tree()
        self.rust = self.work.path / "out/generated"
        self.arb = self.work.path / "out/l10n"
        self.src = self.work.path / "engine/src"
        self.mirror = self.src / "words/mirror.rs"
        self.uses("crate::words::chat::moved_to(&folder);")

    def tearDown(self):
        self.work.cleanup()

    def uses(self, line: str) -> None:
        self.src.mkdir(parents=True, exist_ok=True)
        (self.src / "lib.rs").write_text(f"fn f(folder: String) {{\n    {line}\n}}\n", encoding="utf-8")

    def run_gen(self, *extra: str):
        args = [
            "--locales", str(self.work.locales),
            "--rust", str(self.rust),
            "--arb-dir", str(self.arb),
            "--engine-src", str(self.src),
            "--engine-mirror", str(self.mirror),
            *extra,
        ]
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = gen.main(args)
        return code, out.getvalue(), err.getvalue()

    def test_writes_the_mirror_of_the_words_the_engine_uses(self):
        code, _, err = self.run_gen()
        self.assertEqual((code, err), (0, ""))
        mirror = self.mirror.read_text(encoding="utf-8")
        self.assertIn("pub mod chat {", mirror)
        self.assertIn("pub fn moved_to(folder_name: &str) -> String {", mirror)
        self.assertIn('say("chat-moved-to", &[Arg::Str(folder_name)])', mirror)
        self.assertEqual(self.run_gen("--check"), (0, "", ""))

    def test_check_fails_when_the_mirror_is_stale(self):
        self.run_gen()
        self.mirror.write_text("pub mod chat {}\n", encoding="utf-8")
        code, _, err = self.run_gen("--check")
        self.assertEqual(code, 1)
        self.assertIn("GUARD-LOCALE-GEN", err)
        self.assertIn("mirror.rs:1: out of date", err)

    def test_check_fails_when_the_engine_starts_using_another_word(self):
        self.run_gen()
        self.uses("let _ = crate::words::consent::deny(); crate::words::chat::moved_to(&folder);")
        code, _, err = self.run_gen("--check")
        self.assertEqual(code, 1)
        self.assertIn("mirror.rs:1: out of date", err)
        self.assertEqual(self.run_gen()[0], 0)
        self.assertIn('text("consent-deny")', self.mirror.read_text(encoding="utf-8"))

    def test_brace_imports_are_mirrored(self):
        self.src.joinpath("lib.rs").write_text(
            "use crate::words::{chat::{moved_to as moved}, consent::{deny as no, allow_once}};\n",
            encoding="utf-8",
        )
        self.assertEqual(self.run_gen()[0], 0)
        mirror = self.mirror.read_text(encoding="utf-8")
        self.assertIn("pub fn moved_to(", mirror)
        self.assertIn('text("consent-deny")', mirror)
        self.assertIn('text("consent-allow-once")', mirror)
        self.assertNotIn("pub fn secret_approval(", mirror)

    def test_a_glob_import_mirrors_the_whole_module(self):
        self.src.joinpath("lib.rs").write_text("use crate::words::consent::*;\n", encoding="utf-8")
        self.assertEqual(self.run_gen()[0], 0)
        mirror = self.mirror.read_text(encoding="utf-8")
        self.assertIn('text("consent-deny")', mirror)
        self.assertIn('text("consent-allow-once")', mirror)
        self.assertIn("pub fn secret_approval(", mirror)
        self.assertNotIn("pub mod chat {", mirror)

    def test_a_word_locales_lack_is_refused(self):
        self.uses("crate::words::chat::no_such_word();")
        code, _, err = self.run_gen("--check")
        self.assertEqual(code, 1)
        self.assertIn("chat::no_such_word", err)

    def test_without_engine_paths_a_scratch_run_writes_no_mirror(self):
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = gen.main(["--locales", str(self.work.locales), "--rust", str(self.rust), "--arb-dir", str(self.arb)])
        self.assertEqual(code, 0)
        self.assertFalse(self.mirror.exists())


if __name__ == "__main__":
    unittest.main()
