import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import bench_compare as bc
from guard import perf


def line(mode, root, ms):
    return "bench-json: " + json.dumps({"mode": mode, "root": root, "ms_per_frame": ms, "frames": 600})


class BenchCompare(unittest.TestCase):
    def test_parse_reads_only_bench_json_lines(self):
        log = "noise\n" + line("idle", 3, 0.5) + "\nbench: 1 frames\n" + line("scroll", 120, 4.0) + "\nbench-json: {bad"
        got = bc.parse(log)
        self.assertEqual(got, {"idle": {"root": 3.0, "ms_per_frame": 0.5}, "scroll": {"root": 120.0, "ms_per_frame": 4.0}})

    def test_a_result_within_ten_percent_passes(self):
        base = {"scroll": {"root": 100.0, "ms_per_frame": 4.0}}
        now = {"scroll": {"root": 110.0, "ms_per_frame": 4.3}}
        self.assertEqual(bc.regressions(now, base), [])

    def test_a_result_over_ten_percent_fails(self):
        base = {"scroll": {"root": 100.0, "ms_per_frame": 4.0}}
        now = {"scroll": {"root": 140.0, "ms_per_frame": 5.0}}
        got = bc.regressions(now, base)
        self.assertEqual(len(got), 2)
        self.assertTrue(all("scroll" in p for p in got))

    def test_small_counts_have_room(self):
        self.assertEqual(bc.regressions({"idle": {"root": 2.0}}, {"idle": {"root": 0.0}}), [])

    def test_a_mode_without_a_baseline_is_not_judged(self):
        self.assertEqual(bc.regressions({"hover": {"root": 900.0}}, {"scroll": {"root": 1.0}}), [])

    def test_scroll_over_the_budget_fails(self):
        budgets, _ = perf.parse("[budgets]\n" + "".join(f"{n} = 8\n" for n in perf.NAMES))
        self.assertEqual(bc.budget_problems({"scroll": {"ms_per_frame": 8.0}}, budgets), [])
        got = bc.budget_problems({"scroll": {"ms_per_frame": 9.5}}, budgets)
        self.assertEqual(len(got), 1)
        self.assertIn("chat_scroll_frame_ms", got[0])


if __name__ == "__main__":
    unittest.main()
