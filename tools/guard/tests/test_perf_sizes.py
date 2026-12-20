import json
import subprocess
import tempfile
import unittest
from pathlib import Path

from guard import perf

ROOT = Path(__file__).resolve().parents[3]
SCRIPT = ROOT / "tools/perf/sizes.sh"


def fake_bundle(root, app_bytes, daemon_bytes):
    macos = root / "Notchling.app" / "Contents" / "MacOS"
    macos.mkdir(parents=True)
    (macos / "notchling-app").write_bytes(b"a" * app_bytes)
    (macos / "notchling").write_bytes(b"d" * daemon_bytes)
    return root / "Notchling.app"


def run(*args):
    return subprocess.run(["sh", str(SCRIPT), *map(str, args)], capture_output=True, text=True)


class SizesTests(unittest.TestCase):
    def test_writes_both_sizes_in_megabytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bundle = fake_bundle(root, 12_500_000, 20_000_000)
            out = root / "sizes.json"
            r = run(bundle, out)
            self.assertEqual(r.returncode, 0, r.stderr)
            self.assertEqual(json.loads(out.read_text()), {"app_binary_mb": 12.5, "daemon_binary_mb": 20.0})

    def test_the_file_passes_guard_perf_under_budget_and_fails_over(self):
        budgets, problems = perf.parse((ROOT / perf.FILE).read_text())
        self.assertEqual(problems, [])
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            out = root / "sizes.json"
            (root / "small").mkdir()
            self.assertEqual(run(fake_bundle(root / "small", 1_000, 2_000), out).returncode, 0)
            self.assertEqual(perf.over(budgets, json.loads(out.read_text())), [])
            (root / "big").mkdir()
            self.assertEqual(run(fake_bundle(root / "big", 31_000_000, 41_000_000), out).returncode, 0)
            self.assertEqual(len(perf.over(budgets, json.loads(out.read_text()))), 2)

    def test_a_missing_binary_fails_and_writes_nothing(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            bundle = root / "Notchling.app"
            (bundle / "Contents" / "MacOS").mkdir(parents=True)
            out = root / "sizes.json"
            r = run(bundle, out)
            self.assertEqual(r.returncode, 1)
            self.assertIn("no binary", r.stderr)
            self.assertFalse(out.exists())

    def test_wrong_argument_count_is_a_usage_error(self):
        r = run()
        self.assertEqual(r.returncode, 2)
        self.assertIn("usage", r.stderr)
