import json
import unittest
from pathlib import Path

from guard import lint, quarantine

ROOT = Path(__file__).resolve().parents[3]


def row(**more):
    base = {"test": "a", "check": "unit", "issue": 4, "added": "2026-12-01", "expires": "2026-12-15"}
    base.update(more)
    return base


def problems(*rows):
    return quarantine.problems(json.dumps(list(rows)))


class ParseTest(unittest.TestCase):
    def test_an_empty_file_and_an_empty_list_are_fine(self):
        self.assertEqual(quarantine.problems(""), [])
        self.assertEqual(quarantine.problems(" \n"), [])
        self.assertEqual(quarantine.problems("[]"), [])

    def test_a_good_entry_is_fine_with_and_without_the_optional_keys(self):
        self.assertEqual(problems(row()), [])
        self.assertEqual(problems(row(os="linux", evidence=["https://x.test/1"])), [])

    def test_an_unknown_key_is_refused(self):
        self.assertIn("unknown key 'reason'", problems(row(reason="slow"))[0])

    def test_a_missing_required_key_is_named(self):
        entry = row()
        del entry["issue"]
        self.assertEqual(problems(entry), ["entry 1 has no issue"])

    def test_bad_values_are_refused(self):
        for key, value in (
            ("test", ""), ("check", "a\nb"), ("os", 3), ("issue", 0), ("issue", True), ("issue", "4"),
            ("added", "2026-13-01"), ("expires", "soon"), ("evidence", ["http://x.test"]),
            ("evidence", "https://x.test"), ("evidence", ["https://x.test/a b"]),
        ):
            self.assertTrue(problems(row(**{key: value})), f"{key}={value!r}")

    def test_what_is_not_a_list_of_objects_is_refused(self):
        self.assertTrue(quarantine.problems("{"))
        self.assertTrue(quarantine.problems('{"a": 1}'))
        self.assertTrue(quarantine.problems("[1]"))

    def test_the_size_and_the_count_are_bounded(self):
        self.assertTrue(quarantine.problems(" " * (quarantine.MAX_BYTES + 1)))
        many = [row(test=f"t{i}") for i in range(quarantine.MAX_ENTRIES + 1)]
        self.assertEqual(quarantine.problems(json.dumps(many)), [f"it lists over {quarantine.MAX_ENTRIES} tests"])


class LiveTest(unittest.TestCase):
    def test_a_test_is_live_until_its_expiry_day(self):
        text = json.dumps([row(expires="2026-12-15")])
        self.assertEqual(quarantine.live(text, "unit", "", "2026-12-14"), ["a"])
        self.assertEqual(quarantine.live(text, "unit", "", "2026-12-15"), [])

    def test_the_check_and_os_must_match(self):
        text = json.dumps([row(os="linux")])
        self.assertEqual(quarantine.live(text, "unit", "linux", "2026-12-01"), ["a"])
        self.assertEqual(quarantine.live(text, "unit", "macos", "2026-12-01"), [])
        self.assertEqual(quarantine.live(text, "lint", "linux", "2026-12-01"), [])

    def test_a_broken_file_raises(self):
        with self.assertRaises(ValueError):
            quarantine.live("{", "unit", "", "2026-12-01")


class RuleTest(unittest.TestCase):
    def test_the_rule_fires_on_a_bad_file_and_not_on_a_good_one(self):
        rule = lint.rule("LINT-QUARANTINE-FILE")
        path, bad = rule.bad
        self.assertTrue(rule.applies(path))
        self.assertTrue(rule.check(path, bad.splitlines(), ROOT))
        path, good = rule.good
        self.assertEqual(rule.check(path, good.splitlines(), ROOT), [])

    def test_the_rule_reads_only_that_file(self):
        rule = lint.rule("LINT-QUARANTINE-FILE")
        self.assertFalse(rule.applies(".notchling/delivery.json"))
        self.assertFalse(rule.applies("quarantine.json"))

    def test_the_file_in_this_repository_parses(self):
        path = ROOT / quarantine.PATH
        if path.exists():
            self.assertEqual(quarantine.problems(path.read_text()), [])


if __name__ == "__main__":
    unittest.main()
