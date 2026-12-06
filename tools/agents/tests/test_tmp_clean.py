from __future__ import annotations

import os
import subprocess
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / "check-tmp-clean.sh"


def run(*cmd):
    return subprocess.run(["sh", str(SCRIPT), *cmd], capture_output=True, text=True, timeout=30,
                          stdin=subprocess.DEVNULL, env={**os.environ, "TMPDIR": os.environ.get("TMPDIR", "/tmp")})


class TmpCleanTests(unittest.TestCase):
    def test_a_command_that_leaves_a_folder_fails(self):
        result = run("sh", "-c", 'mkdir "$TMPDIR/nl-leftover-1" "$TMPDIR/nl-leftover-2"')
        self.assertEqual(result.returncode, 1)
        self.assertIn("left 2 entries", result.stderr)
        self.assertIn("nl-leftover-N", result.stderr)

    def test_a_command_that_cleans_up_passes(self):
        result = run("sh", "-c", 'mkdir "$TMPDIR/nl-x" && rmdir "$TMPDIR/nl-x"')
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_the_commands_failure_is_passed_on(self):
        self.assertEqual(run("sh", "-c", "exit 3").returncode, 3)

    def test_the_command_sees_a_fresh_temp_folder(self):
        outer = os.environ.get("TMPDIR", "/tmp")
        result = run("sh", "-c", f'test "$TMPDIR" != "{outer}"')
        self.assertEqual(result.returncode, 0, result.stderr)


if __name__ == "__main__":
    unittest.main()
