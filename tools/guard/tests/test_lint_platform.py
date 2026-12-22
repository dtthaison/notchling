import unittest

from guard import platform_lint
from guard.lint import rule, run
from tests.helpers import make_repo

SRC = "crates/engine/src/x.rs"
TESTS = "crates/engine/src/x_tests.rs"
EMPTY = make_repo({"README.md": "x\n"})


def unix(text, path=SRC, repo=EMPTY):
    return rule("LINT-UNIX-ONLY").check(path, text.splitlines(), repo)


def abs_path(text, path=TESTS, repo=EMPTY):
    return rule("LINT-TEST-ABS-PATH").check(path, text.splitlines(), repo)


def found_in(repo, rule_id, path):
    return [v.line for v in run(repo, [path]) if v.rule == rule_id]


class CfgTests(unittest.TestCase):
    def test_unix_cfgs(self):
        for attr in ("cfg(unix)", "cfg(target_os = \"macos\")", "cfg(all(test, unix))", "cfg(not(windows))",
                     "cfg(any(target_os = \"macos\", target_os = \"linux\"))", "cfg(target_family = \"unix\")",
                     "cfg(not(target_os = \"windows\"))"):
            self.assertTrue(platform_lint.cfg_implies_unix(attr), attr)

    def test_cfgs_that_also_hold_on_windows(self):
        for attr in ("cfg(test)", "cfg(not(unix))", "cfg(any(unix, test))", "cfg(windows)", "cfg_attr(unix, allow(x))",
                     "cfg(any())", "allow(dead_code)"):
            self.assertFalse(platform_lint.cfg_implies_unix(attr), attr)


class UnixOnlyTests(unittest.TestCase):
    def test_bare_use_is_found(self):
        self.assertEqual(unix("use std::os::unix::fs::PermissionsExt;\n"), [(1, "use std::os::unix::fs::PermissionsExt;")])

    def test_grouped_and_other_unix_apis(self):
        text = ("use std::os::{fd::AsRawFd, raw};\n"
                "fn f() { unsafe { libc::kill(1, libc::SIGKILL) }; }\n"
                "use tokio::net::UnixStream;\n"
                "use nix::unistd::Pid;\n")
        self.assertEqual([n for n, _ in unix(text)], [1, 2, 3, 4])

    def test_portable_libc_and_strings_pass(self):
        self.assertEqual(unix('fn f() { let s = "std::os::unix"; libc::getpid(); }\n'), [])

    def test_cfg_on_a_use_or_a_fn(self):
        text = ("#[cfg(unix)]\nuse std::os::unix::fs::MetadataExt;\n"
                "#[cfg(target_os = \"macos\")]\n#[allow(dead_code)]\nfn f<A, B>(a: A, b: B) -> u32 {\n"
                "    use std::os::unix::fs::PermissionsExt;\n    0\n}\n")
        self.assertEqual(unix(text), [])

    def test_cfg_on_a_block_ends_with_it(self):
        text = ("fn f() {\n    #[cfg(unix)]\n    {\n        use std::os::unix::fs::OpenOptionsExt;\n    }\n"
                "    use std::os::unix::fs::FileExt;\n}\n")
        self.assertEqual([n for n, _ in unix(text)], [6])

    def test_cfg_on_a_statement_ends_at_its_semicolon(self):
        text = ("fn f() {\n    #[cfg(unix)]\n    let a = std::os::unix::fs::symlink(x, y);\n"
                "    let b = std::os::unix::fs::symlink(x, y);\n}\n")
        self.assertEqual([n for n, _ in unix(text)], [4])

    def test_cfg_on_a_closure_field_outlasts_the_commas_between_its_bars(self):
        for closure in ["|a, b|", "move |a, b|", "&|a, b|"]:
            text = ("fn f() -> S {\n    S {\n        #[cfg(unix)]\n"
                    f"        hook: {closure} std::os::unix::fs::symlink(a, b),\n"
                    "        other: std::os::unix::fs::symlink(x, y),\n    }\n}\n")
            self.assertEqual([n for n, _ in unix(text)], [5], closure)

    def test_test_cfg_alone_does_not_gate(self):
        text = "#[cfg(test)]\nmod tests {\n    use std::os::unix::fs::PermissionsExt;\n}\n"
        self.assertEqual([n for n, _ in unix(text)], [3])

    def test_inner_cfg_gates_the_file(self):
        self.assertEqual(unix("#![cfg(unix)]\n\nuse std::os::unix::fs::PermissionsExt;\n"), [])

    def test_inner_cfg_in_an_inline_module(self):
        text = "mod a {\n    #![cfg(unix)]\n    use std::os::unix::fs::X;\n}\nuse std::os::unix::fs::Y;\n"
        self.assertEqual([n for n, _ in unix(text)], [5])

    def test_cfg_if_branch(self):
        text = ("cfg_if::cfg_if! {\n    if #[cfg(unix)] {\n        use std::os::unix::fs::X;\n    } else {\n"
                "        use std::os::windows::fs::X;\n    }\n}\n")
        self.assertEqual(unix(text), [])

    def test_file_gated_by_its_mod_declaration(self):
        body = "use std::os::unix::fs::PermissionsExt;\n"
        repo = make_repo({"crates/c/src/lib.rs": "#[cfg(unix)]\nmod a;\nmod b;\n",
                          "crates/c/src/a.rs": body, "crates/c/src/b.rs": body})
        self.assertEqual(found_in(repo, "LINT-UNIX-ONLY", "crates/c/src/a.rs"), [])
        self.assertEqual(found_in(repo, "LINT-UNIX-ONLY", "crates/c/src/b.rs"), [1])

    def test_gating_follows_parents_and_path_attributes(self):
        body = "use std::os::unix::fs::PermissionsExt;\n"
        repo = make_repo({"crates/c/src/lib.rs": "#[cfg(unix)]\npub mod acp;\npub mod open;\n",
                          "crates/c/src/acp/mod.rs": "mod inner;\n",
                          "crates/c/src/acp/inner.rs": body,
                          "crates/c/src/open.rs": "#[cfg(all(test, unix))]\n#[path = \"open_tests.rs\"]\nmod tests;\n",
                          "crates/c/src/open_tests.rs": body,
                          "crates/c/src/other.rs": "#[cfg(test)]\n#[path = \"other_tests.rs\"]\nmod tests;\n",
                          "crates/c/src/other_tests.rs": body})
        self.assertEqual(found_in(repo, "LINT-UNIX-ONLY", "crates/c/src/acp/inner.rs"), [])
        self.assertEqual(found_in(repo, "LINT-UNIX-ONLY", "crates/c/src/open_tests.rs"), [])
        self.assertEqual(found_in(repo, "LINT-UNIX-ONLY", "crates/c/src/other_tests.rs"), [1])

    def test_integration_test_is_its_own_root(self):
        repo = make_repo({"crates/c/tests/t.rs": "use std::os::unix::fs::X;\n",
                          "crates/c/tests/u.rs": "#![cfg(unix)]\nuse std::os::unix::fs::X;\n"})
        self.assertEqual(found_in(repo, "LINT-UNIX-ONLY", "crates/c/tests/t.rs"), [1])
        self.assertEqual(found_in(repo, "LINT-UNIX-ONLY", "crates/c/tests/u.rs"), [])


class TestAbsPathTests(unittest.TestCase):
    def test_absolute_path_literals_are_found(self):
        text = ('fn t() {\n    let a = Path::new("/");\n    let b = PathBuf::from("/Users/me/x");\n'
                '    let c = root.join("/etc");\n    let d = "/tmp/a.json";\n    let e = Path::new(r"/w");\n}\n')
        self.assertEqual([n for n, _ in abs_path(text)], [2, 3, 4, 5, 6])

    def test_slashes_that_are_not_paths_pass(self):
        text = ('fn t() {\n    let a = "/compact";\n    let b = parts.join("/");\n    let c = "https://x.io/tmp/a";\n'
                '    let d = dir.path().join("a/b");\n    let e = r#"{"cwd": Path::new("/x")}"#;\n}\n')
        self.assertEqual(abs_path(text), [])

    def test_unix_gated_tests_pass(self):
        text = '#[cfg(unix)]\n#[test]\nfn t() {\n    let a = Path::new("/");\n}\n'
        self.assertEqual(abs_path(text), [])

    def test_only_test_files(self):
        r = rule("LINT-TEST-ABS-PATH")
        self.assertTrue(r.applies("crates/engine/src/x_tests.rs"))
        self.assertTrue(r.applies("crates/engine/tests/x.rs"))
        self.assertFalse(r.applies("crates/engine/src/x.rs"))
        self.assertFalse(r.applies("crates/engine/src/testutil.rs"))


if __name__ == "__main__":
    unittest.main()
