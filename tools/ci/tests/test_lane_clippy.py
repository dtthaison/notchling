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

    def test_a_crate_edit_checks_that_crate_and_its_users(self):
        self.assertEqual(
            self.args("crates/engine/src/lib.rs"),
            "-p notchling-app -p notchling-embed -p notchling-engine -p notchling-notchlingd -p notchling-notchlingd-bots -p notchling-notchlingd-core",
        )

    def test_a_crate_nothing_uses_checks_that_crate_only(self):
        self.assertEqual(self.args("crates/embed/src/lib.rs"), "-p notchling-embed")

    def test_two_crates_are_both_checked_with_their_users(self):
        self.assertEqual(
            self.args("crates/kit/src/lib.rs", "crates/locale/src/lib.rs"),
            "-p notchling-app -p notchling-embed -p notchling-engine -p notchling-kit -p notchling-locale -p notchling-notchlingd -p notchling-notchlingd-bots -p notchling-notchlingd-core",
        )

    def test_owned_files_check_their_owners_and_users(self):
        self.assertEqual(
            self.args("docs/log-kinds.md"),
            "-p notchling-app -p notchling-embed -p notchling-engine -p notchling-events -p notchling-notchlingd -p notchling-notchlingd-bots -p notchling-notchlingd-core",
        )

    def test_build_files_check_the_workspace(self):
        for path in ("Cargo.lock", "crates/kit/Cargo.toml", ".config/nextest.toml", "locales/en/app.ftl"):
            self.assertEqual(self.args(path), "--workspace", path)

    def test_nothing_rust_means_no_clippy(self):
        self.assertIsNone(self.args("README.md", "docs/notes/ci.md"))
        self.assertIsNone(self.args())

    def test_lane_matches_the_pull_request_scope(self):
        run, packages = scope.plan(["crates/kit/src/lib.rs"], metadata())
        self.assertEqual(self.args("crates/kit/src/lib.rs"), scope.cargo_args(packages))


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
        self.assertEqual(out.strip(), "-p notchling-app -p notchling-notchlingd")
        self.assertIn("cargo clippy -p notchling-app -p notchling-notchlingd --all-targets --locked --target-dir /tmp/t -- -D warnings", err)

    def test_print_with_nothing_to_check(self):
        code, out, err = self.run_main(["README.md"])
        self.assertEqual(code, 0)
        self.assertEqual(out, "")
        self.assertIn("no clippy", err)


if __name__ == "__main__":
    unittest.main()
