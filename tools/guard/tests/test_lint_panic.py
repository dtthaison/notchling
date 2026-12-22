import contextlib
import io
import json
import unittest

from guard import lint
from guard.lint import UNSAFE_CRATES, rule
from tests.helpers import git, make_repo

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
                     "let g = m.lock().unwrap_or_else(|e| e.into_inner());", "let v = x.map(Option::unwrap_or_default);",
                     "let e = x.map_or(Result::unwrap_or, f);", "let v = x.expected(1);",
                     "let r = std::panic::catch_unwind(f);", "if todo != 1 {}"]:
            self.assertEqual(panics(text), [], text)

    def test_flags_the_error_side_and_functions_passed_by_name(self):
        for text in ["let e = x.expect_err(\"why\");", "let e = x.unwrap_err();", "let v = a.map(Option::unwrap);",
                     "let v = a.map(Result::unwrap);", "let v = a.map(Option::<u8>::unwrap);",
                     "let v = zip(a, b, Option::expect);", "let v = zip(a, b, std::result::Result::expect);"]:
            self.assertEqual(len(panics(text)), 1, text)

    def test_flags_expect_with_its_bracket_on_the_next_line(self):
        self.assertEqual([n for n, _ in panics("let v = x\n    .expect\n    (\"there\");\n")], [2])

    def test_the_message_says_to_rename_a_method_named_expect(self):
        self.assertIn("rename", rule("LINT-NO-PANIC").why)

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

    def shipped_lines(self, *lines):
        return [n for n, _ in panics("\n".join(("fn f() {",) + lines + ("}",)) + "\n")]

    def test_a_test_only_match_arm_does_not_hide_the_next_one(self):
        self.assertEqual(self.shipped_lines("match v {", "#[cfg(test)]", "A => 1,", "B => x.unwrap(),", "}"), [5])
        self.assertEqual(self.shipped_lines("match v {", "#[cfg(test)]", "A | C => 1,", "B => x.unwrap(),", "}"), [5])
        self.assertEqual(self.shipped_lines("match v {", "#[cfg(test)]", "| A => 1,", "B => x.unwrap(),", "}"), [5])

    def test_a_test_only_shorthand_field_does_not_hide_the_next_one(self):
        self.assertEqual(self.shipped_lines("S {", "#[cfg(test)]", "hook,", "v: x.unwrap(),", "}"), [5])
        self.assertEqual(self.shipped_lines("S {", "#[cfg(test)]", "union,", "v: x.unwrap(),", "}"), [5])

    def test_a_test_only_list_element_does_not_hide_the_next_one(self):
        self.assertEqual(self.shipped_lines("let v = [", "#[cfg(test)]", "rig(),", "x.unwrap(),", "];"), [5])

    def test_a_less_than_does_not_hide_the_next_field(self):
        for value in ["a < b", "1 << 3", "a <= b", "a > b"]:
            found = self.shipped_lines("S {", "#[cfg(test)]", f"hook: {value},", "v: x.unwrap(),", "}")
            self.assertEqual(found, [5], value)

    def test_the_commas_of_a_generic_do_not_end_a_test_only_field(self):
        for hook in ["hook: HashMap::<String, Vec<u8>>::from([(a.unwrap(), b)]),",
                     "hook: HashMap<String, Vec<u8>>::default().get(k).unwrap(),"]:
            found = self.shipped_lines("S {", "#[cfg(test)]", hook, "v: x.unwrap(),", "}")
            self.assertEqual(found, [5], hook)
        text = "struct S {\n    #[cfg(test)]\n    hook: HashMap<\n        String,\n        [u8; X.unwrap()],\n    >,\n}\n"
        self.assertEqual(panics(text), [])

    def test_the_commas_of_a_test_only_item_do_not_end_it(self):
        item = "#[cfg(test)]\npub(crate) fn f<A, B>(a: A) -> Result<A, B>\nwhere\n    A: X,\n    B: Y,\n{\n    a.unwrap()\n}\n"
        self.assertEqual(panics(item), [])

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

    def test_a_file_is_test_only_when_every_declaration_of_it_is(self):
        body = "fn f() { x.unwrap(); }\n"
        repo = make_repo({
            "crates/engine/src/lib.rs": "#[cfg(test)]\nmod rig;\nmod daemon;\n#[cfg(test)]\nmod only;\n",
            "crates/engine/src/daemon/mod.rs": "mod wiring;\n",
            "crates/engine/src/daemon/wiring.rs": "#[path = \"../rig.rs\"]\nmod far;\n"
                                                  "#[cfg(test)]\n#[path = \"../only.rs\"]\nmod too;\n",
            "crates/engine/src/rig.rs": body,
            "crates/engine/src/only.rs": body,
        })
        self.assertEqual(len(panics(body, "crates/engine/src/rig.rs", repo)), 1)
        self.assertEqual(panics(body, "crates/engine/src/only.rs", repo), [])

    def test_a_file_that_shipped_code_includes_is_shipped(self):
        body = "fn f() { x.unwrap(); }\n"
        repo = make_repo({
            "crates/engine/src/lib.rs": "#[cfg(test)]\nmod rig;\n#[cfg(test)]\nmod kit;\nmod daemon;\n",
            "crates/engine/src/daemon/mod.rs": "mod wiring;\n",
            "crates/engine/src/daemon/wiring.rs": "include!(\n    \"../rig.rs\"\n);\n#[cfg(test)]\ninclude!(\"../kit.rs\");\n"
                                                  "const S: &str = \"include!(\\\"../kit.rs\\\")\";\n",
            "crates/engine/src/rig.rs": body,
            "crates/engine/src/kit.rs": body,
        })
        self.assertEqual(len(panics(body, "crates/engine/src/rig.rs", repo)), 1)
        self.assertEqual(panics(body, "crates/engine/src/kit.rs", repo), [])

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

    def repo(self, guard_on_main='Rule("A-FIRST", "why")\n'):
        root = make_repo({
            str(lint.BASELINE): json.dumps({"entries": self.OLD}),
            "tools/guard/guard/lint.py": guard_on_main,
            ENGINE: "fn f() { x.unwrap(); }\n",
        })
        git(root, "update-ref", "refs/remotes/origin/main", "HEAD")
        return root

    def refused(self, root):
        before = (root / lint.BASELINE).read_text()
        code, out = self.add(root)
        self.assertEqual(code, 1)
        self.assertIn("GUARD-BASELINE", out)
        self.assertEqual((root / lint.BASELINE).read_text(), before)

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

    def test_refuses_a_rule_that_main_already_has(self):
        self.refused(self.repo('Rule("LINT-NO-PANIC", "why")\n'))

    def test_refuses_when_main_cannot_be_read(self):
        root = self.repo()
        git(root, "update-ref", "-d", "refs/remotes/origin/main")
        self.refused(root)

    def test_refuses_an_unknown_rule(self):
        self.assertEqual(self.add(self.repo(), "LINT-NOT-A-RULE")[0], 1)


class StaleTests(unittest.TestCase):
    def test_a_fixed_panic_leaves_no_free_slot(self):
        entry = "LINT-NO-PANIC|crates/engine/src/x.rs|x.unwrap();"
        found = [lint.Violation("LINT-NO-PANIC", ENGINE, 1, "x.unwrap();")]
        self.assertEqual(lint.stale_counts(found, [entry]), [])
        self.assertEqual(len(lint.stale_counts(found, [entry, entry])), 1)
        self.assertEqual(len(lint.stale_counts([], [entry])), 1)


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
