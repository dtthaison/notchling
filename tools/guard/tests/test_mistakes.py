import unittest
from pathlib import Path

from guard.lint import rule

SRC = "crates/engine/src/accounts/x.rs"
TESTS = "crates/engine/src/x_tests.rs"
REPO = Path(".")


def config(text, path=SRC):
    return rule("LINT-USER-CONFIG-WRITE").check(path, text.splitlines(), REPO)


def tautology(text, path=TESTS):
    return rule("LINT-TAUTOLOGICAL-TEST").check(path, text.splitlines(), REPO)


class UserConfigWriteTests(unittest.TestCase):
    def test_fs_write_of_a_named_config(self):
        self.assertEqual(len(config('fn f(h: &Path) { fs::write(h.join(".claude").join("settings.json"), b"{}").ok(); }')), 1)

    def test_file_create_of_codex_auth(self):
        self.assertEqual(len(config('fn f(h: &Path) { let f = File::create(h.join(".codex").join("auth.json"))?; }')), 1)

    def test_codex_folder_bound_earlier(self):
        text = ('fn f(home: &Path) {\n'
                '    let codex = home.join(".codex");\n'
                '    fs::write(codex.join("config.toml"), b"x").ok();\n'
                '}\n')
        self.assertEqual([line for line, _ in config(text)], [3])

    def test_cargo_config_in_a_scratch_folder_passes(self):
        text = ('fn f(temp: &Path, vendored: String) {\n'
                '        if std::fs::create_dir_all(temp.join(".cargo"))\n'
                '            .and_then(|()| std::fs::write(temp.join(".cargo").join("config.toml"), vendored))\n'
                '            .is_err()\n'
                '        {\n'
                '            return;\n'
                '        }\n'
                '}\n')
        self.assertEqual(config(text), [])

    def test_names_outside_their_tool_folder_pass(self):
        self.assertEqual(config('fn f(d: &Path) { fs::write(d.join("auth.json"), b"x").ok(); }'), [])
        self.assertEqual(config('fn f(d: &Path) { fs::write(d.join("settings.json"), b"x").ok(); }'), [])
        self.assertEqual(config('fn f(d: &Path) { fs::write(d.join(".gemini").join("settings.json"), b"x").ok(); }'), [])
        self.assertEqual(len(config('fn f(d: &Path) { fs::write(d.join(".gemini").join("oauth_creds.json"), b"x").ok(); }')), 1)

    def test_path_bound_earlier_in_the_function(self):
        text = ('fn f(home: &Path, text: &str) {\n'
                '    let path = home.join(".claude.json");\n'
                '    std::fs::write(&path, text).ok();\n'
                '}\n')
        self.assertEqual(config(text), [(3, "std::fs::write(&path, text).ok();")])

    def test_write_then_rename_over_the_config(self):
        text = ('fn f(home: &Path, text: &str) {\n'
                '    let target = home\n'
                '        .join(".claude")\n'
                '        .join("settings.json");\n'
                '    let temp = home.join("x.tmp");\n'
                '    fs::write(&temp, text).ok();\n'
                '    fs::rename(&temp, &target).ok();\n'
                '}\n')
        self.assertEqual([line for line, _ in config(text)], [7])

    def test_call_split_over_lines(self):
        text = 'fn f(h: &Path) {\n    fs::write(\n        h.join(".codex/config.toml"),\n        b"x",\n    )\n    .ok();\n}\n'
        self.assertEqual([line for line, _ in config(text)], [2])

    def test_binding_in_another_function_is_not_seen(self):
        text = ('fn a(h: &Path) { let path = h.join(".claude.json"); }\n'
                'fn b(path: &Path) {\n'
                '    fs::write(path, b"x").ok();\n'
                '}\n')
        self.assertEqual(config(text), [])

    def test_own_files_and_data_argument_pass(self):
        self.assertEqual(config('fn f(d: &Path) { fs::write(d.join("lanes.json"), b"x").ok(); }'), [])
        text = ('fn f(h: &Path, d: &Path) {\n'
                '    let data = fs::read(h.join(".claude.json")).unwrap();\n'
                '    fs::write(d.join("copy"), data).ok();\n'
                '}\n')
        self.assertEqual(config(text), [])

    def test_names_in_comments_and_messages_pass(self):
        self.assertEqual(config('fn f(d: &Path) { fs::write(d.join("x"), "settings.json was here").ok(); }'), [])
        self.assertEqual(config('fn f(d: &Path) { fs::write(d.join("x"), b"x").ok(); }\n// fs::write(".claude.json")'), [])

    def test_write_private_passes(self):
        self.assertEqual(config('fn f(h: &Path) { write_private(&h.join(".claude.json"), b"x").ok(); }'), [])

    def test_inline_test_module_is_skipped(self):
        text = ('fn f() {}\n#[cfg(test)]\nmod tests {\n'
                '    fn t(h: &Path) { fs::write(h.join(".claude.json"), b"x").unwrap(); }\n}\n')
        self.assertEqual(config(text), [])

    def test_helper_module_and_test_files_are_exempt(self):
        r = rule("LINT-USER-CONFIG-WRITE")
        self.assertFalse(r.applies("crates/platform/src/files.rs"))
        self.assertFalse(r.applies("crates/engine/src/hooks_tests.rs"))
        self.assertFalse(r.applies("crates/engine/tests/hooks.rs"))
        self.assertTrue(r.applies("crates/engine/src/hooks/install.rs"))


class TautologicalTestTests(unittest.TestCase):
    def test_identical_sides(self):
        self.assertEqual(len(tautology("fn t() { assert_eq!(a, a); }")), 1)
        self.assertEqual(len(tautology('fn t() { assert_ne!(cfg.name, cfg.name, "msg"); }')), 1)

    def test_identical_sides_over_lines(self):
        self.assertEqual([line for line, _ in tautology("fn t() {\n    assert_eq!(\n        value,\n        value\n    );\n}\n")], [2])

    def test_same_call_twice_is_a_determinism_check(self):
        self.assertEqual(tautology("#[test]\nfn t() { assert_eq!(hash(&a), hash(&a)); }"), [])

    def test_assert_true_and_excluded_middle(self):
        self.assertEqual(len(tautology("fn t() { assert!(true); }")), 1)
        self.assertEqual(len(tautology("fn t() { assert!(ok || !ok); }")), 1)
        self.assertEqual(len(tautology("fn t() { assert!(!ok || ok); }")), 1)
        self.assertEqual(tautology("fn t() { assert!(ok || !other); }"), [])
        self.assertEqual(tautology("fn t() { debug_assert!(true); }"), [])

    def test_assert_in_a_string_is_not_seen(self):
        self.assertEqual(tautology('fn t() { let s = "assert!(true)"; check(s); }'), [])

    def test_test_that_calls_nothing(self):
        found = tautology("#[test]\nfn nothing() {\n    let x = 1;\n}\n")
        self.assertEqual(found, [(2, "fn nothing() {")])
        self.assertEqual(len(tautology("#[test]\nfn empty() {}\n")), 1)

    def test_test_calling_a_helper_passes(self):
        self.assertEqual(tautology("#[test]\nfn renders() {\n    golden(\"x\");\n}\n"), [])
        self.assertEqual(tautology("#[tokio::test]\nasync fn waits() {\n    run().await;\n}\n"), [])

    def test_constant_it_just_built(self):
        text = '#[test]\nfn t() {\n    let name = "a";\n    assert_eq!(name, "a");\n}\n'
        self.assertEqual([line for line, _ in tautology(text)], [4])

    def test_constant_used_or_shadowed_in_between_passes(self):
        used = "#[test]\nfn t() {\n    let n = 5;\n    let m = double(n);\n    assert_eq!(n, 5);\n}\n"
        shadowed = "#[test]\nfn t() {\n    let n = 5;\n    let n = double(\n        n);\n    assert_eq!(n, 5);\n}\n"
        mutable = "#[test]\nfn t() {\n    let mut n = 5;\n    bump(&mut n);\n    assert_eq!(n, 5);\n}\n"
        self.assertEqual(tautology(used), [])
        self.assertEqual(tautology(shadowed), [])
        self.assertEqual(tautology(mutable), [])

    def test_braces_in_a_multi_line_raw_string_do_not_end_the_test(self):
        text = ('#[test]\n'
                'fn look_alikes() {\n'
                '    let text = r#"{"hooks":{"PreToolUse":[{"matcher":"Artifact","hooks":[\n'
                '      {"type":"command","command":"echo hook"},\n'
                '      {"type":"command"}, {"command": 5}, "text", 7, null\n'
                '    ]}]}}"#;\n'
                '    assert!(detect(text).unwrap().is_empty());\n'
                '}\n')
        self.assertEqual(tautology(text), [])

    def test_asserts_inside_a_multi_line_string_are_not_seen(self):
        text = ('fn f() {\n'
                '    let src = "\n'
                '        assert!(true);\n'
                '        assert_eq!(a, a);\n'
                '    ";\n'
                '    check(src);\n'
                '}\n')
        self.assertEqual(tautology(text), [])

    def test_computed_value_passes(self):
        self.assertEqual(tautology("#[test]\nfn t() {\n    let n = parse(\"5\");\n    assert_eq!(n, 5);\n}\n"), [])

    def test_fixtures_excluded(self):
        r = rule("LINT-TAUTOLOGICAL-TEST")
        self.assertFalse(r.applies("crates/engine/tests/fixtures/sample/x.rs"))
        self.assertTrue(r.applies("crates/engine/tests/sessions.rs"))


if __name__ == "__main__":
    unittest.main()
