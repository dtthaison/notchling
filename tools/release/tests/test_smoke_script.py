import os
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
SCRIPT = ROOT / "tools" / "release" / "smoke.sh"

FAKE_NOTCHLING = """#!/bin/sh
case "$1" in
  daemon) sleep 30 ;;
  status) [ -n "${FAKE_SILENT:-}" ] && exit 1; echo "{\\"version\\": \\"${FAKE_VERSION:-2.1.0}\\", \\"pid\\":1}" ;;
esac
"""


def fake_bundle(folder):
    macos = Path(folder) / "Notchling.app" / "Contents" / "MacOS"
    macos.mkdir(parents=True)
    binary = macos / "notchling"
    binary.write_text(FAKE_NOTCHLING)
    binary.chmod(binary.stat().st_mode | stat.S_IXUSR)
    return Path(folder) / "Notchling.app"


def run(args, env=None):
    full = dict(os.environ, TMPDIR=tempfile.gettempdir())
    full.update(env or {})
    return subprocess.run(["sh", str(SCRIPT), *args], capture_output=True, text=True, env=full, timeout=60)


class SmokeScript(unittest.TestCase):
    def test_it_is_a_posix_script_with_set_eu_and_a_cleanup_trap(self):
        text = SCRIPT.read_text()
        self.assertTrue(text.startswith("#!/bin/sh\nset -eu\n"))
        self.assertIn("trap finish EXIT INT TERM", text)
        self.assertIn("status --json", text)
        self.assertIn("NOTCHLING_DATA_ROOT", text)

    def test_a_bad_version_or_no_arguments_is_a_usage_error(self):
        self.assertEqual(run([]).returncode, 2)
        self.assertEqual(run(["v2.1.0"]).returncode, 2)

    def test_it_never_falls_back_to_the_installed_app(self):
        self.assertEqual(run(["2.1.0"]).returncode, 2)
        self.assertNotIn("/Applications", SCRIPT.read_text())

    def test_it_fails_when_the_daemon_answers_with_another_version(self):
        with tempfile.TemporaryDirectory() as folder:
            bundle = fake_bundle(folder)
            done = run(["2.1.0", str(bundle)], {"FAKE_VERSION": "2.0.9"})
            self.assertEqual(done.returncode, 5, done.stderr)

    def test_it_passes_when_the_daemon_answers_and_leaves_nothing_behind(self):
        with tempfile.TemporaryDirectory() as folder:
            bundle = fake_bundle(folder)
            before = set(os.listdir(tempfile.gettempdir()))
            done = run(["2.1.0", str(bundle)])
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertIn("answered status --json", done.stdout)
            left = [n for n in set(os.listdir(tempfile.gettempdir())) - before if n.startswith("notchling-smoke")]
            self.assertEqual(left, [])

    def test_it_fails_when_the_daemon_never_answers(self):
        with tempfile.TemporaryDirectory() as folder:
            bundle = fake_bundle(folder)
            done = run(["2.1.0", str(bundle)], {"FAKE_SILENT": "1", "SMOKE_TRIES": "2", "SMOKE_WAIT": "0"})
            self.assertEqual(done.returncode, 4, done.stderr)

    def test_it_refuses_a_missing_bundle(self):
        done = run(["2.1.0", "/nonexistent/Notchling.app"])
        self.assertEqual(done.returncode, 3)


if __name__ == "__main__":
    unittest.main()
