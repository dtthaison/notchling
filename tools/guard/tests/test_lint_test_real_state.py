import unittest

from guard.lint import rule
from tests.helpers import make_repo

TEST = "crates/engine/src/x_tests.rs"
SRC = "crates/engine/src/x.rs"
REPO = make_repo({"README.md": "x\n"})


def found(path, text):
    return rule("LINT-TEST-REAL-STATE").check(path, text.splitlines(), REPO)


class TestRealStateTests(unittest.TestCase):
    def test_flags_the_real_tools_in_a_test_file(self):
        for text in ['let o = Command::new("ssh").arg("h").output();',
                     'let o = std::process::Command::new("gh").args(["api"]).output();',
                     'let o = Command::new("/usr/bin/ssh").output();',
                     'let o = Command::new("/usr/bin/security").arg("dump-keychain").output();',
                     'let o = Command::new("security").output();',
                     'let o = Command::new(SECURITY).output();',
                     'let o = Command::new(keychain::SECURITY).output();',
                     'let o = Command::new(KEYCHAIN_PROGRAM).output();',
                     'let keys = Keys { runner: Arc::new(SystemSecurity), user: u };']:
            self.assertEqual(len(found(TEST, text)), 1, text)

    def test_allows_fakes_scripts_and_other_programs(self):
        for text in ['let o = Command::new("git").output();',
                     'let o = Command::new("/bin/sh").output();',
                     'let runner = MemoryKeychain::new();',
                     'let argv = ["/usr/bin/security", "find-generic-password"];',
                     'assert!(read_only("/usr/bin/security find-generic-password"));',
                     'let o = Command::new("sshd-fake").output();',
                     '// Command::new("ssh")']:
            self.assertEqual(found(TEST, text), [], text)

    def test_flags_a_home_read_next_to_an_agent_folder(self):
        text = 'let home = dirs::home_dir().unwrap();\nlet p = home.join(".claude").join("settings.json");'
        self.assertEqual([n for n, _ in found(TEST, text)], [1])
        text = 'let p = std::env::var("HOME").unwrap();\nlet c = Path::new(&p).join(".codex");'
        self.assertEqual(len(found(TEST, text)), 1)
        text = 'let c = PathBuf::from(".gemini");\nlet p = std::env::var_os("HOME");'
        self.assertEqual(len(found(TEST, text)), 1)

    def test_allows_a_home_read_with_no_agent_folder_near(self):
        text = 'let p = std::env::var("HOME").unwrap_or_default();\nassert_eq!(r.out, p);'
        self.assertEqual(found(TEST, text), [])
        far = 'let p = std::env::var("HOME").unwrap();\n' + "let x = 1;\n" * 12 + 'let c = ".claude";'
        self.assertEqual(found(TEST, far), [])

    def test_a_temp_root_passes(self):
        text = 'let home = TempDir::new("h");\nlet p = home.path(".claude/settings.json");'
        self.assertEqual(found(TEST, text), [])

    def test_in_a_source_file_only_the_test_module_counts(self):
        body = 'fn f() { Command::new("ssh").output(); }\n'
        self.assertEqual(found(SRC, body), [])
        module = "#[cfg(test)]\nmod tests {\n    fn t() { Command::new(\"ssh\").output(); }\n}\n"
        self.assertEqual(found(SRC, body + module), [(4, 'fn t() { Command::new("ssh").output(); }')])

    def test_test_files_are_scanned_from_the_first_line(self):
        for path in ["crates/a/src/x_tests.rs", "crates/a/src/tests_x.rs", "crates/a/src/tests.rs",
                     "crates/a/tests/x.rs", "crates/a/src/testutil.rs", "crates/a/src/test_support.rs"]:
            self.assertEqual(len(found(path, 'Command::new("gh");')), 1, path)

    def test_applies_to_rust_under_crates(self):
        r = rule("LINT-TEST-REAL-STATE")
        self.assertTrue(r.applies(TEST))
        self.assertFalse(r.applies("tools/guard/x.rs"))
        self.assertFalse(r.applies("apps/flutter/lib/x.dart"))


if __name__ == "__main__":
    unittest.main()
