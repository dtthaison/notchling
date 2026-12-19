import argparse
import os
import subprocess
import sys

import scope


def git_lines(*args):
    out = subprocess.run(["git", *args], check=True, capture_output=True).stdout
    return [p.decode("utf-8") for p in out.split(b"\0") if p]


def merge_base(base):
    out = subprocess.run(["git", "merge-base", "HEAD", base], check=True, capture_output=True, text=True)
    return out.stdout.strip()


def lane_files(base):
    files = git_lines("diff", "--name-only", "-z", "--no-renames", merge_base(base))
    files += git_lines("ls-files", "--others", "--exclude-standard", "-z")
    return sorted(set(files))


def lane_args(files, metadata):
    if not [f for f in files if f]:
        return None
    run, packages = scope.plan(files, metadata)
    if not run:
        return None
    return scope.cargo_args(packages)


def clippy_command(args, extra):
    return ["cargo", "clippy", *args.split(), "--all-targets", "--locked", *extra, "--", "-D", "warnings"]


def main(argv=None):
    ap = argparse.ArgumentParser(description="cargo clippy on the crates this lane changed and the crates that use them", allow_abbrev=False)
    ap.add_argument("--base", default="origin/main")
    ap.add_argument("--files-from")
    ap.add_argument("--metadata")
    ap.add_argument("--print", action="store_true", dest="dry")
    ns, extra = ap.parse_known_args(argv)
    if extra and extra[0] == "--":
        extra = extra[1:]
    try:
        files = scope.read_files(ns.files_from) if ns.files_from else lane_files(ns.base)
        args = lane_args(files, scope.load_metadata(ns.metadata))
    except Exception as exc:
        print("unsure (%s): full workspace" % type(exc).__name__, file=sys.stderr)
        args = "--workspace"
    if args is None:
        print("no changed file can affect Rust: no clippy", file=sys.stderr)
        return 0
    if not scope.valid_args(args):
        args = "--workspace"
    cmd = clippy_command(args, extra)
    print(" ".join(cmd), file=sys.stderr)
    if ns.dry:
        print(args)
        return 0
    sys.stdout.flush()
    os.execvp(cmd[0], cmd)


if __name__ == "__main__":
    sys.exit(main())
