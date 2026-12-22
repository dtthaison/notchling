import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from guard import perf
from tests.helpers import make_repo

ROOT = Path(__file__).resolve().parents[3]
PKG = ROOT / "tools/guard"
GOOD = "[budgets]\n" + "".join(f"{name} = 10\n" for name in perf.NAMES)


def repo_with(text):
    return make_repo({perf.FILE: text})


def results_file(root, values):
    path = root / "results.json"
    path.write_text(json.dumps(values))
    return path


class PerfTests(unittest.TestCase):
    def test_the_committed_file_is_well_formed_with_the_agreed_numbers(self):
        budgets, problems = perf.parse((ROOT / perf.FILE).read_text())
        self.assertEqual(problems, [])
        self.assertEqual(budgets, {
            "cold_start_ms": 300, "app_memory_start_mb": 150, "app_memory_day_mb": 400,
            "idle_cpu_chat_percent": 2, "daemon_memory_mb": 150, "chat_scroll_frame_minstructions": 24,
            "app_binary_mb": 30, "daemon_binary_mb": 40,
        })

    def test_good_file_parses(self):
        budgets, problems = perf.parse(GOOD)
        self.assertEqual(problems, [])
        self.assertEqual(len(budgets), len(perf.NAMES))

    def test_comments_and_decimals_are_read(self):
        text = "# top\n" + GOOD.replace("cold_start_ms = 10", "cold_start_ms = 2.5  # tight")
        budgets, problems = perf.parse(text)
        self.assertEqual(problems, [])
        self.assertEqual(budgets["cold_start_ms"], 2.5)

    def test_missing_budget_is_named(self):
        _, problems = perf.parse(GOOD.replace("daemon_binary_mb = 10\n", ""))
        self.assertEqual(len(problems), 1)
        self.assertIn("daemon_binary_mb", problems[0])

    def test_unknown_budget_is_refused(self):
        _, problems = perf.parse(GOOD + "warm_start_ms = 5\n")
        self.assertEqual(len(problems), 1)
        self.assertIn("warm_start_ms", problems[0])

    def test_second_value_is_refused(self):
        _, problems = perf.parse(GOOD + "cold_start_ms = 5\n")
        self.assertEqual(len(problems), 1)
        self.assertIn("second value", problems[0])

    def test_zero_and_words_are_refused(self):
        _, zero = perf.parse(GOOD.replace("cold_start_ms = 10", "cold_start_ms = 0"))
        self.assertTrue(any("not above zero" in p for p in zero))
        _, words = perf.parse(GOOD.replace("cold_start_ms = 10", 'cold_start_ms = "fast"'))
        self.assertTrue(any("name = number" in p for p in words))

    def test_pair_outside_the_table_is_refused(self):
        _, problems = perf.parse("cold_start_ms = 10\n" + GOOD)
        self.assertTrue(any("outside" in p for p in problems))

    def test_other_table_is_refused(self):
        _, problems = perf.parse(GOOD + "[extra]\n")
        self.assertTrue(any("[extra]" in p for p in problems))

    def test_over_budget_is_listed_and_equal_passes(self):
        budgets, _ = perf.parse(GOOD)
        self.assertEqual(perf.over(budgets, {"cold_start_ms": 10, "app_binary_mb": 3}), [])
        problems = perf.over(budgets, {"cold_start_ms": 10.5, "app_binary_mb": 11})
        self.assertEqual(len(problems), 2)
        self.assertTrue(all(p.startswith(perf.RULE) for p in problems))

    def test_results_with_a_typo_or_a_bad_value_fail(self):
        budgets, _ = perf.parse(GOOD)
        self.assertEqual(len(perf.over(budgets, {"cold_start": 1})), 1)
        for bad in ("1", True, -1, None, float("nan")):
            self.assertEqual(len(perf.over(budgets, {"cold_start_ms": bad})), 1, bad)
        self.assertEqual(len(perf.over(budgets, [1])), 1)

    def test_check_reads_the_file_and_results(self):
        root = repo_with(GOOD)
        self.assertEqual(perf.check(root), [])
        self.assertEqual(perf.check(root, results_file(root, {"cold_start_ms": 9})), [])
        self.assertEqual(len(perf.check(root, results_file(root, {"cold_start_ms": 11}))), 1)

    def test_missing_file_and_unreadable_results(self):
        self.assertTrue(perf.check(Path(tempfile.mkdtemp()))[0].startswith(perf.RULE))
        root = repo_with(GOOD)
        (root / "results.json").write_text("not json")
        self.assertTrue(perf.check(root, root / "results.json")[0].startswith(perf.RULE))
        self.assertEqual(len(perf.check(root, root / "absent.json")), 1)

    def run_cli(self, root, *args):
        env = {**os.environ, "PYTHONPATH": str(PKG)}
        return subprocess.run([sys.executable, "-m", "guard", "perf", "--repo", str(root), *args],
                              capture_output=True, text=True, env=env, cwd=ROOT)

    def test_command_exits_nonzero_over_budget_only(self):
        root = repo_with(GOOD)
        self.assertEqual(self.run_cli(root).returncode, 0)
        self.assertEqual(self.run_cli(root, "--results", str(results_file(root, {"cold_start_ms": 1}))).returncode, 0)
        over = self.run_cli(root, "--results", str(results_file(root, {"cold_start_ms": 99})))
        self.assertEqual(over.returncode, 1)
        self.assertIn("cold_start_ms", over.stdout)


if __name__ == "__main__":
    unittest.main()
