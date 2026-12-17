import json
import tempfile
import unittest
from pathlib import Path

from guard import agentpaths, apponly

RULE = apponly.RULE + ":"


def golden(app=(), app_via=(), internal=(), covered=(), agent=("a.ask", "a.read")):
    ops = [{"op": op, "tier": "agent", "acts": True} for op in agent]
    ops += [{"op": op, "tier": "app", "acts": True} for op in app]
    ops += [{"op": op, "tier": "app", "acts": True, "via": "a.ask"} for op in app_via]
    rows = [{"command": "a", "usage": "notchling a", "consent": "none", "exits": [0], "ops": ops},
            {"command": "b c", "usage": "notchling b c", "consent": "none", "exits": [0], "ops": []}]
    lists = [{"op": op, "why": "app_ui"} for op in internal]
    lists += [{"op": op, "why": "app_ui", "via": "a.ask"} for op in covered]
    lists += [{"op": "h.hook", "why": "hook"}]
    return json.dumps({"commands": rows, "planned": [{"op": "p.later", "feature": "f", "phase": 2}],
                       "userOnly": [{"op": "u.mine", "feature": "f", "why": "w"}], "internal": lists})


def table(op, reason, why="because", via=None):
    text = f'[ops."{op}"]\nreason = "{reason}"\nwhy = "{why}"\n'
    return text + (f'via = "{via}"\n' if via is not None else "")


class AppOnlySetTests(unittest.TestCase):
    def test_app_only_is_app_tier_or_app_ui_without_a_via(self):
        data = agentpaths.parse(golden(app=["a.put"], app_via=["a.covered"], internal=["i.ui"], covered=["i.done"]))
        self.assertEqual(sorted(apponly.app_only_ops(data)), ["a.put", "i.ui"])

    def test_settings_is_a_whole_part_of_the_name(self):
        self.assertTrue(apponly.is_settings("embed.settings"))
        self.assertTrue(apponly.is_settings("settings.set_acting"))
        self.assertFalse(apponly.is_settings("bots.settingsish"))


class ReasonTests(unittest.TestCase):
    def setUp(self):
        self.golden = golden(app=["a.put"], internal=["i.ui", "i.settings"])

    def check(self, text):
        return apponly.check_reasons(self.golden, text)

    def good(self):
        return (table("a.put", "keep") + table("i.ui", "plumbing")
                + table("i.settings", "via", via="a.ask"))

    def test_every_op_with_a_reason_passes(self):
        self.assertEqual(self.check(self.good()), [])

    def test_trailing_comments_and_comment_lines_pass(self):
        text = "# header\n" + self.good().replace('reason = "keep"', 'reason = "keep"   # keep | via | plumbing')
        self.assertEqual(self.check(text), [])

    def test_a_via_may_name_a_command(self):
        text = table("a.put", "via", via="notchling b c") + table("i.ui", "plumbing") + table("i.settings", "keep")
        self.assertEqual(self.check(text), [])

    def test_an_op_without_a_table_fails(self):
        problems = self.check(table("a.put", "keep") + table("i.settings", "keep"))
        self.assertEqual(len(problems), 1)
        self.assertTrue(problems[0].startswith(RULE))
        self.assertIn("i.ui", problems[0])

    def test_an_empty_why_fails(self):
        problems = self.check(self.good().replace(table("a.put", "keep"), table("a.put", "keep", why="  ")))
        self.assertEqual(len(problems), 1)
        self.assertIn("a.put", problems[0])
        self.assertIn("no why", problems[0])

    def test_a_missing_why_fails(self):
        text = self.good().replace(table("a.put", "keep"), '[ops."a.put"]\nreason = "keep"\n')
        problems = self.check(text)
        self.assertEqual(len(problems), 1)
        self.assertIn("no why", problems[0])

    def test_an_unknown_reason_fails(self):
        problems = self.check(self.good().replace(table("a.put", "keep"), table("a.put", "later")))
        self.assertEqual(len(problems), 1)
        self.assertIn("'later'", problems[0])

    def test_a_via_reason_without_a_via_fails(self):
        problems = self.check(self.good().replace(table("a.put", "keep"), table("a.put", "via")))
        self.assertEqual(len(problems), 1)
        self.assertIn("names no via", problems[0])

    def test_a_via_naming_nothing_fails(self):
        for via in ("a.gone", "a.put", "u.mine", "p.later", "notchling nothing"):
            with self.subTest(via=via):
                text = self.good().replace(table("i.settings", "via", via="a.ask"), table("i.settings", "via", via=via))
                problems = self.check(text)
                self.assertEqual(len(problems), 1)
                self.assertTrue(problems[0].startswith(RULE))
                self.assertIn(repr(via), problems[0])

    def test_a_via_on_another_reason_fails(self):
        problems = self.check(self.good().replace(table("a.put", "keep"), table("a.put", "keep", via="a.ask")))
        self.assertEqual(len(problems), 1)
        self.assertIn("names a via", problems[0])

    def test_a_settings_control_marked_plumbing_fails(self):
        text = self.good().replace(table("i.settings", "via", via="a.ask"), table("i.settings", "plumbing"))
        problems = self.check(text)
        self.assertEqual(len(problems), 1)
        self.assertIn("i.settings", problems[0])
        self.assertIn("Settings control", problems[0])

    def test_an_entry_for_an_op_that_is_no_longer_app_only_fails(self):
        for op in ("a.ask", "h.hook", "u.mine", "p.later"):
            with self.subTest(op=op):
                problems = self.check(self.good() + table(op, "keep"))
                self.assertEqual(len(problems), 1)
                self.assertIn(op, problems[0])
                self.assertIn("no longer app_only", problems[0])

    def test_an_entry_for_no_op_fails(self):
        problems = self.check(self.good() + table("a.gone", "keep"))
        self.assertEqual(len(problems), 1)
        self.assertIn("no op of", problems[0])

    def test_a_covered_op_needs_no_table(self):
        text_golden = golden(app=["a.put"], app_via=["a.covered"], internal=["i.ui", "i.settings"], covered=["i.done"])
        self.assertEqual(apponly.check_reasons(text_golden, self.good()), [])
        problems = apponly.check_reasons(text_golden, self.good() + table("i.done", "keep"))
        self.assertEqual(len(problems), 1)
        self.assertIn("no longer app_only", problems[0])

    def test_a_table_listed_twice_fails(self):
        problems = self.check(self.good() + table("a.put", "keep"))
        self.assertEqual(len(problems), 1)
        self.assertIn("second time", problems[0])

    def test_an_unknown_key_or_line_fails(self):
        for extra in ('owner = "me"\n', "reason = keep\n", "[ops.a.put]\n", 'why = """x"""\n'):
            with self.subTest(extra=extra):
                problems = self.check(self.good() + extra)
                self.assertTrue(problems)
                self.assertTrue(all(p.startswith(RULE) for p in problems))

    def test_a_key_before_any_table_fails(self):
        problems = self.check('reason = "keep"\n' + self.good())
        self.assertEqual(len(problems), 1)
        self.assertIn(":1 ", problems[0])

    def test_a_missing_file_fails(self):
        problems = apponly.check_reasons(self.golden, None)
        self.assertEqual(len(problems), 1)
        self.assertIn("is missing", problems[0])

    def test_a_broken_golden_fails(self):
        problems = apponly.check_reasons("{", self.good())
        self.assertEqual(len(problems), 1)
        self.assertTrue(problems[0].startswith(RULE))


class RepoTests(unittest.TestCase):
    def test_a_repo_without_the_golden_has_nothing_to_check(self):
        with tempfile.TemporaryDirectory() as d:
            self.assertEqual(apponly.check(Path(d)), [])

    def test_a_repo_with_the_golden_reads_the_toml(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / agentpaths.GOLDEN).parent.mkdir(parents=True)
            (root / agentpaths.GOLDEN).write_text(golden(app=["a.put"]), encoding="utf-8")
            self.assertEqual(len(apponly.check(root)), 1)
            (root / apponly.REASONS_FILE).parent.mkdir(parents=True)
            (root / apponly.REASONS_FILE).write_text(table("a.put", "keep"), encoding="utf-8")
            self.assertEqual(apponly.check(root), [])

    def test_this_repository_passes(self):
        repo = Path(__file__).resolve().parents[3]
        self.assertTrue((repo / agentpaths.GOLDEN).is_file())
        self.assertEqual(apponly.check(repo), [])


if __name__ == "__main__":
    unittest.main()
