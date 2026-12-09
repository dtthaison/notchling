import argparse
import re
import sys
from datetime import date
from pathlib import Path

from guard import quarantine

SAFE = re.compile(r"^[A-Za-z0-9_:.\-/]+$")


def live_names(text, check, os_name, today):
    return quarantine.live(text, check, os_name, today)


def nextest_filter(names):
    safe = [name for name in names if SAFE.match(name)]
    if not safe:
        return "all()"
    return "not (" + " | ".join(f"test(={name})" for name in safe) + ")"


def read(path):
    try:
        return Path(path).read_text(encoding="utf-8")
    except FileNotFoundError:
        return ""


def main(argv=None, today=None):
    parser = argparse.ArgumentParser(prog="quarantine_filter")
    parser.add_argument("command", choices=("names", "nextest"))
    parser.add_argument("--check", required=True)
    parser.add_argument("--os", default="")
    parser.add_argument("--file", default=quarantine.PATH)
    parser.add_argument("--today", default=today or date.today().isoformat())
    args = parser.parse_args(argv)
    try:
        names = live_names(read(args.file), args.check, args.os, args.today)
    except (ValueError, OSError) as error:
        print(f"quarantine_filter: {args.file}: {error}", file=sys.stderr)
        return 1
    for name in names:
        if not SAFE.match(name):
            print(f"quarantine_filter: skipped {name!r}: not a plain test name", file=sys.stderr)
    if args.command == "names":
        for name in names:
            print(name)
    else:
        print(nextest_filter(names))
    return 0


if __name__ == "__main__":
    sys.exit(main())
