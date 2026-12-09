import tempfile
import unittest
from pathlib import Path

from guard import lint


RULE = lint.rule("LINT-NO-SECRET")
TEST_PATH = "crates/engine/src/route_tests.rs"
WORD = "Ad8aD9b87zPA3mcvG1nH56mW"
KEY_HEADER = "-----BEGIN " + "PRIVATE KEY-----"
KEY_FOOTER = "-----END " + "PRIVATE KEY-----"


class SecretLintTests(unittest.TestCase):
    def test_finds_each_shape_without_returning_the_credential(self):
        samples = {
            "anthropic": ["sk-" + "ant-" + WORD],
            "github": ["gh" + prefix + "_" + WORD for prefix in "po"] + ["github_" + "pat_" + WORD * 3],
            "slack": ["xox" + "b-10001-10002-" + WORD],
            "aws": ["AK" + "IA" + WORD[:16].upper()],
            "pem": [KEY_HEADER],
            "jwt": [".".join(("ey" + "J" + WORD, WORD, WORD))],
        }
        for kind, tokens in samples.items():
            for token in tokens:
                with self.subTest(kind=kind):
                    [(line, text)] = RULE.check(TEST_PATH, ["", token], Path("."))
                    self.assertEqual(line, 2)
                    self.assertRegex(text, rf"^{kind} sha256=[a-f0-9]{{64}}$")
                    self.assertNotIn(token, text)

    def test_known_fakes_pass(self):
        self.assertEqual(RULE.check(TEST_PATH, ["AKIAIOSFODNN7EXAMPLE", "sk-ant-not-a-real-token"], Path(".")), [])

    def test_scans_fixtures_and_inline_rust_tests(self):
        token = "gh" + "p_" + WORD
        files = {
            "protocol/fixtures/output.json": token,
            "crates/engine/src/route.rs": f'const PROD: &str = "{token}";\n'
            f'#[cfg(test)]\nmod tests {{\n    const T: &str = "{token}";\n}}\n',
            "apps/flutter/test/route_test.dart": token,
            "tools/guard/guard/route.py": token,
        }
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            for name, content in files.items():
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content, encoding="utf-8")
            hits = lint.run(root, list(files))
        self.assertEqual([(hit.path, hit.line) for hit in hits if hit.rule == RULE.id],
                         [("protocol/fixtures/output.json", 1), ("crates/engine/src/route.rs", 4),
                          ("apps/flutter/test/route_test.dart", 1)])

    def test_pem_baseline_cannot_hide_a_different_key_at_the_same_path(self):
        for separator in ("\n", r"\n"):
            with self.subTest(separator=separator):
                old, new = [
                    lint.Violation(RULE.id, TEST_PATH, *RULE.check(
                        TEST_PATH, separator.join([KEY_HEADER, body, KEY_FOOTER]).splitlines(), Path(".")
                    )[0])
                    for body in ("YWJj", "ZGVm")
                ]
                self.assertEqual(lint.new_violations([new], [lint.fingerprint(old)]), [new])
