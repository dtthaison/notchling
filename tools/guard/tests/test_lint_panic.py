import contextlib
import io
import json
import unittest

from guard import lint
from guard.lint import UNSAFE_CRATES, rule
from tests.helpers import make_repo

ENGINE = "crates/engine/src/x.rs"
REPO = make_repo({"README.md": "x\n"})


def panics(text, path=ENGINE, repo=REPO):
    return rule("LINT-NO-PANIC").check(path, text.splitlines(), repo)


def unsafe(text, path="crates/events/src/x.rs"):
    return rule("LINT-UNSAFE-CRATES").check(path, text.splitlines(), REPO)


def quiet(call):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = call()
    return code, out.getvalue()


class NoPanicTests(unittest.TestCase):
    def test_flags_each_panic(self):
        for text in ["let v = x.unwrap();", "let v = x.expect(\"there\");", "panic!(\"no\");",
                     "_ => unreachable!(),", "todo!()", "unimplemented!()", "std::panic!(\"no\")"]:
            self.assertEqual(len(panics(text)), 1, text)

    def test_allows_what_cannot_panic(self):
        for text in ["let v = x.unwrap_or(0);", "let v = x.unwrap_or_default();",
                     "let g = m.lock().unwrap_or_else(|e| e.into_inner());", "let e = x.expect_err(\"why\");",
                     "let r = std::panic::catch_unwind(f);", "if todo != 1 {}"]:
            self.assertEqual(panics(text), [], text)

    def test_ignores_strings_and_comments(self):
        self.assertEqual(panics('// x.unwrap()\nlet s = "x.unwrap() panic!";\nlet r = r#"todo!"#;'), [])
        self.assertEqual(panics('let s = "first\n x.unwrap();\n last";'), [])

    def test_ignores_inline_test_code_only(self):
        module = "#[cfg(test)]\nmod tests {\n    fn t() { x.unwrap(); }\n}\n"
        self.assertEqual(panics(module), [])
        self.assertEqual(len(panics(module + "fn f() { x.unwrap(); }\n")), 1)
        self.assertEqual(panics("#[cfg(all(test, unix))]\nfn helper() { x.unwrap(); }\n"), [])
        self.assertEqual(panics("#[test]\nfn t() { x.unwrap(); }\n"), [])
        self.assertEqual(len(panics("#[cfg(any(unix, test))]\nfn f() { x.unwrap(); }\n")), 1)
        self.assertEqual(len(panics("#[cfg(not(test))]\nfn f() { x.unwrap(); }\n")), 1)

    def test_a_test_only_field_does_not_hide_the_next_one(self):
        text = "fn f() -> S {\n    S {\n        #[cfg(test)]\n        hook: None,\n        v: x.unwrap(),\n    }\n}\n"
        self.assertEqual([n for n, _ in panics(text)], [5])

    def test_reads_the_cfg_on_the_mod_line_in_another_file(self):
        body = "fn f() { x.unwrap(); }\n"
        repo = make_repo({
            "crates/engine/src/lib.rs": "#[cfg(test)]\nmod rig;\n#[cfg(any(test, feature = \"testkit\"))]\n"
                                        "pub mod kit;\npub mod fake;\nmod daemon;\nmod machine;\n",
            "crates/engine/src/daemon/mod.rs": "mod wiring;\n",
            "crates/engine/src/daemon/wiring.rs": "#[cfg(test)]\n#[path = \"../machine/far_rig.rs\"]\nmod far;\n",
            "crates/engine/src/rig.rs": body,
            "crates/engine/src/kit.rs": body,
            "crates/engine/src/fake.rs": body,
            "crates/engine/src/machine/far_rig.rs": body,
        })
        for path in ["crates/engine/src/rig.rs", "crates/engine/src/kit.rs", "crates/engine/src/machine/far_rig.rs"]:
            self.assertEqual(panics(body, path, repo), [], path)
        self.assertEqual(len(panics(body, "crates/engine/src/fake.rs", repo)), 1)

    def test_applies_to_the_daemon_crates_outside_test_files(self):
        r = rule("LINT-NO-PANIC")
        for crate in ["notchlingd", "engine", "work", "local-api"]:
            self.assertTrue(r.applies(f"crates/{crate}/src/a/b.rs"), crate)
        for path in ["crates/app/src/x.rs", "crates/engine/src/x_tests.rs", "crates/engine/src/tests.rs",
                     "crates/engine/src/testutil.rs", "crates/engine/src/test_support.rs",
                     "crates/engine/tests/all/x.rs"]:
            self.assertFalse(r.applies(path), path)


class AddRuleTests(unittest.TestCase):
    OLD = ["Z-LAST|b|y", "A-FIRST|z|x", "A-FIRST|a|x"]

    def repo(self):
        return make_repo({
            str(lint.BASELINE): json.dumps({"entries": self.OLD}),
            ENGINE: "fn f() { x.unwrap(); }\n",
        })

    def add(self, root, rule_id="LINT-NO-PANIC"):
        return quiet(lambda: lint.main(root, add_rule=rule_id))

    def test_adds_only_that_rule_and_keeps_the_rest_in_order(self):
        root = self.repo()
        code, _ = self.add(root)
        self.assertEqual(code, 0)
        self.assertEqual(lint.read_baseline(root / lint.BASELINE),
                         ["LINT-NO-PANIC|crates/engine/src/x.rs|fn f() { x.unwrap(); }"] + self.OLD)

    def test_refuses_a_rule_with_entries(self):
        root = self.repo()
        self.add(root)
        (root / ENGINE).write_text("fn f() { x.unwrap(); }\nfn g() { y.unwrap(); }\n")
        before = (root / lint.BASELINE).read_text()
        code, out = self.add(root)
        self.assertEqual(code, 1)
        self.assertIn("GUARD-BASELINE", out)
        self.assertEqual((root / lint.BASELINE).read_text(), before)

    def test_refuses_an_unknown_rule(self):
        self.assertEqual(self.add(self.repo(), "LINT-NOT-A-RULE")[0], 1)


class UnsafeCratesTests(unittest.TestCase):
    def test_flags_unsafe_in_another_crate(self):
        for text in ["fn f() { unsafe { g() } }", "unsafe impl Send for S {}", "pub unsafe fn f() {}"]:
            self.assertEqual(len(unsafe(text)), 1, text)
            self.assertEqual(len(unsafe(text, "crates/new/tests/all/x.rs")), 1, text)

    def test_allows_listed_crates(self):
        for crate, why in UNSAFE_CRATES.items():
            self.assertTrue(why, crate)
            self.assertEqual(unsafe("unsafe { g() }", f"crates/{crate}/src/x.rs"), [], crate)

    def test_ignores_words(self):
        for text in ["#![forbid(unsafe_code)]", 'let s = "unsafe link";', "// unsafe", "let not_unsafe = 1;",
                     'let s = "a\n unsafe link\n";']:
            self.assertEqual(unsafe(text), [], text)


if __name__ == "__main__":
    unittest.main()
