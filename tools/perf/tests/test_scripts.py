import os
import subprocess
import tempfile
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
JOB_SECONDS = 60 * 60

PERL = """#!/bin/sh
shift 2
echo "$@" >> "$CALLS"
shift
exec "$@"
"""
CARGO = """#!/bin/sh
case " $* " in
*" --no-run "*) exit "${BUILD_ENDS:-0}" ;;
esac
if [ -n "${NOTCHLING_PERF_OUT:-}" ]; then echo '{}' > "$NOTCHLING_PERF_OUT"; fi
"""
PYTHON = """#!/bin/sh
exit 0
"""


class Scripts(unittest.TestCase):
    def run_script(self, name, build_ends=0):
        with tempfile.TemporaryDirectory() as folder:
            fakes = Path(folder) / "bin"
            fakes.mkdir()
            for tool, text in (("perl", PERL), ("cargo", CARGO), ("python3", PYTHON)):
                path = fakes / tool
                path.write_text(text)
                path.chmod(0o755)
            calls = Path(folder) / "calls"
            env = {
                **os.environ,
                "PATH": f"{fakes}{os.pathsep}{os.environ['PATH']}",
                "CALLS": str(calls),
                "BUILD_ENDS": str(build_ends),
            }
            env.pop("NOTCHLING_PERF_OUT", None)
            done = subprocess.run(
                ["sh", str(REPO / "tools" / "perf" / name), str(Path(folder) / "out.json")],
                env=env, cwd=folder, capture_output=True, text=True, timeout=60,
            )
            made = [line.split(" ", 2) for line in calls.read_text().splitlines()]
        return done.returncode, [(int(limit), rest) for limit, tool, rest in made if tool == "cargo"]

    def test_the_build_has_its_own_limit_and_the_measurement_a_shorter_one(self):
        longest = []
        for name in ("bench.sh", "soak.sh"):
            with self.subTest(name):
                code, calls = self.run_script(name)
                self.assertEqual(code, 0)
                self.assertEqual(len(calls), 2, calls)
                (build, what), (measure, then) = calls
                self.assertIn("--no-run", what)
                self.assertNotIn("--no-run", then)
                self.assertGreaterEqual(build, 4 * measure)
                self.assertEqual(what.replace(" --no-run", ""), then.split(" --test all")[0] + " --test all")
                longest.append((build, measure))
        build = max(b for b, _ in longest)
        self.assertLessEqual(build + sum(m for _, m in longest), JOB_SECONDS)

    def test_a_build_that_fails_measures_nothing(self):
        for name in ("bench.sh", "soak.sh"):
            with self.subTest(name):
                code, calls = self.run_script(name, build_ends=101)
                self.assertNotEqual(code, 0)
                self.assertEqual(len(calls), 1, calls)


if __name__ == "__main__":
    unittest.main()
