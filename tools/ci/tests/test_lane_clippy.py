import contextlib
import io
import json
import os
import tempfile
import unittest

import lane_clippy
import scope
from tests.test_scope import metadata


class LaneArgsTests(unittest.TestCase):
    def args(self, *files):
        return lane_clippy.lane_args(list(files), metadata())

    def test_a_crate_edit_checks_that_crate_only(self):
        self.assertEqual(self.args("crates/engine/src/lib.rs"), "-p notchling-engine")

    def test_two_crates_are_both_checked(self):
        self.assertEqual(
            self.args("crates/kit/src/lib.rs", "crates/locale/src/lib.rs"),
            "-p notchling-kit -p notchling-locale",
        )

    def test_owned_files_check_their_owners(self):
        self.assertEqual(self.args("docs/log-kinds.md"), "-p notchling-events")

    def test_build_files_check_the_workspace(self):
        for path in ("Cargo.lock", "crates/kit/Cargo.toml", ".config/nextest.toml", "locales/en/app.ftl"):
            self.assertEqual(self.args(path), "--workspace", path)

    def test_nothing_rust_means_no_clippy(self):
        self.assertIsNone(self.args("README.md", "docs/notes/ci.md"))
        self.assertIsNone(self.args())

    def test_scope_still_adds_dependents(self):
        run, packages = scope.plan(["crates/kit/src/lib.rs"], metadata())
        self.assertEqual(packages, ["notchling-app", "notchling-kit", "notchling-notchlingd"])


class CommandTests(unittest.TestCase):
    def test_extra_cargo_args_go_before_the_lint_flags(self):
        self.assertEqual(
            lane_clippy.clippy_command("-p notchling-kit", ["--target-dir", "/tmp/t"]),
            ["cargo", "clippy", "-p", "notchling-kit", "--all-targets", "--locked", "--target-dir", "/tmp/t", "--", "-D", "warnings"],
        )

    def run_main(self, files, *extra):
        with tempfile.TemporaryDirectory() as tmp:
            listed = os.path.join(tmp, "files")
            meta = os.path.join(tmp, "meta.json")
            with open(listed, "w") as fh:
                fh.write("\n".join(files))
            with open(meta, "w") as fh:
                json.dump(metadata(), fh)
            out, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                code = lane_clippy.main(["--files-from", listed, "--metadata", meta, "--print", *extra])
            return code, out.getvalue(), err.getvalue()

    def test_print_shows_the_args_and_the_command(self):
        code, out, err = self.run_main(["crates/app/src/main.rs"], "--target-dir", "/tmp/t")
        self.assertEqual(code, 0)
        self.assertEqual(out.strip(), "-p notchling-app")
        self.assertIn("cargo clippy -p notchling-app --all-targets --locked --target-dir /tmp/t -- -D warnings", err)

    def test_print_with_nothing_to_check(self):
        code, out, err = self.run_main(["README.md"])
        self.assertEqual(code, 0)
        self.assertEqual(out, "")
        self.assertIn("no clippy", err)


if __name__ == "__main__":
    unittest.main()
