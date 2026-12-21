import importlib.util
import json
import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SCRIPT = ROOT / "tools/perf/check-times.sh"


def run(*args, env=None):
    merged = dict(os.environ)
    merged.pop("CHECK_TIMES_LANE_LIMIT", None)
    merged.pop("CHECK_TIMES_FULL_LIMIT", None)
    merged.update(env or {})
    return subprocess.run(["bash", str(SCRIPT), *map(str, args)], capture_output=True, text=True, env=merged)


class CheckTimesTests(unittest.TestCase):
    def test_a_dry_run_writes_the_json_shape_and_runs_nothing(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "times.json"
            r = run("--dry-run", out)
            self.assertEqual(r.returncode, 0, r.stderr)
            data = json.loads(out.read_text())
            self.assertEqual(
                sorted(data),
                ["dry_run", "full_suite", "lane_checks", "machine", "passed"],
            )
            self.assertIs(data["dry_run"], True)
            self.assertIs(data["passed"], True)
            self.assertIsInstance(data["machine"], str)
            for key, limit in (("lane_checks", 300), ("full_suite", 900)):
                self.assertEqual(
                    sorted(data[key]),
                    ["exit_status", "limit_seconds", "ok", "seconds"],
                )
                self.assertEqual(data[key]["limit_seconds"], limit)
                self.assertEqual(data[key]["seconds"], 0)
                self.assertEqual(data[key]["exit_status"], 0)
                self.assertIs(data[key]["ok"], True)

    def test_the_flag_may_come_after_the_path(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "times.json"
            self.assertEqual(run(out, "--dry-run").returncode, 0)
            self.assertTrue(out.exists())

    def test_lane_checks_over_five_minutes_fail(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "times.json"
            r = run("--dry-run", out, env={"CHECK_TIMES_FAKE_LANE": "301"})
            self.assertEqual(r.returncode, 1)
            self.assertIn("lane checks took 301s", r.stderr)
            data = json.loads(out.read_text())
            self.assertIs(data["lane_checks"]["ok"], False)
            self.assertIs(data["full_suite"]["ok"], True)
            self.assertIs(data["passed"], False)

    def test_exactly_the_limit_passes(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "times.json"
            r = run("--dry-run", out, env={"CHECK_TIMES_FAKE_LANE": "300", "CHECK_TIMES_FAKE_FULL": "900"})
            self.assertEqual(r.returncode, 0, r.stderr)

    def test_the_full_suite_over_fifteen_minutes_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "times.json"
            r = run("--dry-run", out, env={"CHECK_TIMES_FAKE_FULL": "901"})
            self.assertEqual(r.returncode, 1)
            self.assertIn("full suite took 901s", r.stderr)
            data = json.loads(out.read_text())
            self.assertIs(data["lane_checks"]["ok"], True)
            self.assertIs(data["full_suite"]["ok"], False)

    def test_the_limits_can_be_lowered_for_a_slower_or_faster_machine(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "times.json"
            r = run(
                "--dry-run",
                out,
                env={"CHECK_TIMES_FAKE_LANE": "40", "CHECK_TIMES_LANE_LIMIT": "30"},
            )
            self.assertEqual(r.returncode, 1)
            self.assertEqual(json.loads(out.read_text())["lane_checks"]["limit_seconds"], 30)

    def test_a_missing_path_or_unknown_flag_is_a_usage_error(self):
        for args in ([], ["--dry-run"], ["--bogus", "x.json"]):
            r = run(*args)
            self.assertEqual(r.returncode, 2, args)
            self.assertIn("usage", r.stderr)

    def test_two_paths_are_a_usage_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            r = run("--dry-run", Path(tmp) / "a.json", Path(tmp) / "b.json")
            self.assertEqual(r.returncode, 2)
            self.assertFalse((Path(tmp) / "a.json").exists())

    def test_a_limit_that_is_not_a_number_is_a_usage_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            r = run("--dry-run", Path(tmp) / "a.json", env={"CHECK_TIMES_LANE_LIMIT": "5m"})
            self.assertEqual(r.returncode, 2)
            self.assertIn("whole seconds", r.stderr)


class TimeSetsTests(unittest.TestCase):
    def load(self):
        spec = importlib.util.spec_from_file_location("time_sets", ROOT / "tools/perf/time_sets.py")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        return module

    def config(self):
        return {
            "sets": {
                "fast": {"steps": [{"id": "fmt", "run": ["a"]}]},
                "full": {
                    "extends": "fast",
                    "steps": [
                        {"id": "tests", "run": ["b"]},
                        {"id": "windows", "run": ["tools/check-windows.sh"]},
                    ],
                },
            }
        }

    def test_the_lane_set_is_the_fast_steps_plus_the_windows_step_in_its_changed_mode(self):
        steps = self.load().plan(self.config(), "lane")
        self.assertEqual([s["id"] for s in steps], ["fmt", "windows"])
        self.assertEqual(steps[1]["run"], ["tools/check-windows.sh", "--changed"])

    def test_the_full_set_runs_every_step_whole(self):
        steps = self.load().plan(self.config(), "full")
        self.assertEqual([s["id"] for s in steps], ["fmt", "tests", "windows"])
        self.assertEqual(steps[2]["run"], ["tools/check-windows.sh"])

    def test_the_repo_sets_plan_without_error(self):
        module = self.load()
        config = json.loads((ROOT / ".notchling/checks.json").read_text())
        self.assertTrue(module.plan(config, "lane"))
        self.assertTrue(module.plan(config, "full"))

    def test_a_step_over_its_limit_is_killed_with_its_children(self):
        module = self.load()
        with tempfile.TemporaryDirectory() as tmp:
            marker = Path(tmp) / "child-alive"
            script = f"sleep 30 & echo $! > {marker}; wait"
            code = module.run_step(["bash", "-c", script], 1)
            self.assertEqual(code, module.TIMEOUT_STATUS)
            pid = int(marker.read_text())
            with self.assertRaises(ProcessLookupError):
                for _ in range(20):
                    os.kill(pid, 0)
                    time.sleep(0.1)


if __name__ == "__main__":
    unittest.main()
