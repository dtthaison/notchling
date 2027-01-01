#!/usr/bin/env python3
import argparse
import contextlib
import errno
import hashlib
import json
import os
import pwd
import re
import select
import selectors
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time
from collections import Counter
from dataclasses import dataclass, field
from pathlib import Path

DROP_ROOT = Path("/Users/Shared/notchling-checks")
CACHE_ROOT = Path("/Users/Shared/notchling-cache")
FLUTTER_PATHS = ("/opt/notchling/flutter/bin", "/opt/homebrew/bin", "/usr/local/bin")
LOCK_PATHS = {"cargo": "Cargo.lock", "pub": "apps/flutter/pubspec.lock"}
KINDS = {"repro_main", "repro_branch", "full", "docs", "flutter", "self_test"}
JOB = re.compile(r"[A-Za-z0-9_][A-Za-z0-9_-]{0,63}\Z")
SHA = re.compile(r"(?:[0-9a-f]{40}|[0-9a-f]{64})\Z")
TEST_PART = re.compile(r"[A-Za-z0-9][A-Za-z0-9._:/-]{0,239}\Z")
MAX_FILE = 2 * 1024 * 1024
MAX_OUTPUT = MAX_FILE - 1024
MAX_TIMEOUT = 3600
MAX_EVIDENCE = 64 * 1024
SCRIPT = "check.sh"
HELPER = "test-temp.sh"
SCOPE = "scope.py"
ONLY_FILE = "only.sh"
TESTS = "NOTCHLING_CHECK_TESTS"
SUITES = "NOTCHLING_CHECK_SUITES"
PROGRAMS = "NOTCHLING_CHECK_PROGRAMS"
PROGRAMS_FILE = "programs.txt"
TARGET = re.compile(r"(?:-p [A-Za-z0-9_][\w.@-]* )?--(?:lib|(?:bin|test|example|bench) [A-Za-z0-9_][\w-]*)\Z")
SOURCES = re.compile(rb"^\[source", re.MULTILINE)
STARTED = "Started the tests of "
PROGRAM = re.compile(r" +(Running .+ \(.+\)|Doc-tests .+)")
COUNTS = re.compile(r"test result: .*?(\d+) failed;")
END = re.compile(r"test (\S+) \.\.\. (ok|FAILED)")
FAILED = "FAILED"
PASSED_AGAIN = "Failed, then passed when run again:"
ON_BASE = "Also fails without this change:"
ONLY_HERE = "Failed here and is not known to fail without this change:"
UNCLEAR = "No failed test was excused and the check can't pass, because it is not clear how these ended:"
NO_PROGRAM = "The test programs: their list is missing, damaged, too long or names none"
NO_LIST = "The failed tests: their list is missing, damaged or too long"
NOT_STARTED = "No test program of these crates started:"
NOT_COMPARED = "The check was stopped before it was clear whether these fail every time and without this change:"
OTHERS = "The other crates' tests did not run here."
EMPTIES = """find "$@" -type d ! -perm -700 -exec chmod u+rwx {} \\; 2>/dev/null
find "$@" -flags +uchg -exec chflags nouchg {} + 2>/dev/null
shift
for at do [ -d "$at" ] && [ ! -L "$at" ] || { rm -f "$at"; mkdir -p "$at"; }; done
find "$@" -mindepth 1 -delete
[ -z "$(find "$@" -mindepth 1 2>&1)" ]"""
MORE_TRIES = 2
FEW = 10
ONLY_TESTS = 3
ANY_STEP = 1
LEADER_S = 0.1
REST_S = 1.0
NAME = re.compile(r"\w[\w:]*")
CRATE = re.compile(r"[A-Za-z0-9_][\w-]*")
MOST_NAMED = 2000
MOST_NAMED_BYTES = 200_000
MOST_CRATES = 400
DISK_FULL = "disk_full"
TOO_BIG = "too_big"
GREW = b"\nThe check wrote more than 25 GB and was stopped.\n"
ONLY = """#!/bin/sh
chosen=
while [ "$#" -gt 0 ]; do
    if [ "$1" = -- ]; then
        shift
        break
    fi
    [ "$1" != "${CARGO_PKG_NAME:-}" ] || chosen=1
    shift
done
[ -n "$chosen" ] || exit 0
echo "Started the tests of $CARGO_PKG_NAME"
exec "$@"
"""


class Refused(Exception):
    def __init__(self, reason, output=b""):
        super().__init__(reason)
        self.output = output


GIT = "/usr/bin/git"
SANDBOX_EXEC = "/usr/bin/sandbox-exec"
BWRAP = "/usr/bin/bwrap"
SYSTEM = ("/bin", "/usr/bin", "/usr/lib", "/usr/libexec", "/usr/share", "/lib", "/lib64",
          "/System/Library", "/Library/Developer/CommandLineTools", "/Applications/Xcode.app/Contents/Developer")


def fenced(argv, platform=None, exists=os.path.exists, *, writes=(), reads=()):
    platform = platform or sys.platform
    allowed = [p for p in SYSTEM if exists(p)] + [str(p) for p in reads if exists(p)]
    if platform == "darwin" and exists(SANDBOX_EXEC):
        profile = ["(version 1)", "(deny default)", "(deny network*)", "(allow process-exec process-fork)",
                   "(allow sysctl-read)", "(allow file-read* file-write* (literal \"/dev/null\"))",
                   "(allow file-read* (literal \"/dev/urandom\") (literal \"/dev/random\"))"]
        args = [SANDBOX_EXEC]
        for i, path in enumerate(allowed):
            args.extend(["-D", f"R{i}={path}"])
            profile.append(f'(allow file-read* (subpath (param "R{i}")))')
        for i, path in enumerate(writes):
            args.extend(["-D", f"W{i}={Path(path).resolve()}"])
            profile.append(f'(allow file-read* file-write* (subpath (param "W{i}")))')
        return [*args, "-p", "\n".join(profile), *argv]
    if platform.startswith("linux") and exists(BWRAP):
        args = [BWRAP, "--die-with-parent", "--unshare-all", "--dev", "/dev", "--proc", "/proc"]
        for path in allowed:
            args.extend(["--ro-bind", path, path])
        for path in writes:
            args.extend(["--bind", str(path), str(path)])
        return [*args, "--", *argv]
    raise Refused("runner_error")


class Deadline(Exception):
    output = b""


class Stopped(Exception):
    pass


def on_stop(signum, frame):
    raise Stopped()


@dataclass
class Process:
    code: int
    output: bytes


@dataclass
class Program:
    name: str
    crate: str = ""
    failed: list = field(default_factory=list)
    told: object = None
    broken: bool = False


def ended(pid, wait):
    if not hasattr(select, "kqueue"):
        time.sleep(min(wait, 0.05))
        return os.waitid(os.P_PID, pid, os.WEXITED | os.WNOWAIT | os.WNOHANG) is not None
    with contextlib.closing(select.kqueue()) as queue, contextlib.suppress(ProcessLookupError):
        end = select.kevent(pid, select.KQ_FILTER_PROC, select.KQ_EV_ADD, select.KQ_NOTE_EXIT)
        return bool(queue.control([end], 1, wait))
    return True


def end_group(child):
    with contextlib.suppress(ProcessLookupError, PermissionError):
        if child.returncode is None:
            os.killpg(child.pid, signal.SIGKILL)
    child.wait(timeout=5)


def run_process(argv, cwd, env, deadline, max_output=MAX_OUTPUT, watch=None, every=1.0, limits=None):
    if deadline <= time.monotonic():
        raise Deadline()
    next_look = time.monotonic() + every

    def look():
        nonlocal next_look
        now = time.monotonic()
        if now >= deadline:
            raise Deadline()
        if watch is None:
            return deadline - now
        if now >= next_look:
            found = watch()
            if found:
                raise Refused(found)
            next_look = time.monotonic() + every
        return min(deadline - now, every)

    with subprocess.Popen(
        argv, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT, start_new_session=True, preexec_fn=limits,
    ) as child:
        output, clipped, talks = bytearray(), False, True

        def heard():
            nonlocal clipped
            block = os.read(child.stdout.fileno(), 65536)
            keep = max_output - len(output)
            output.extend(block[:keep])
            clipped |= len(block) > keep
            return bool(block)

        with selectors.DefaultSelector() as reader:
            reader.register(child.stdout, selectors.EVENT_READ)
            try:
                while not ended(child.pid, 0 if talks else look()):
                    if talks and reader.select(min(look(), LEADER_S)):
                        talks = heard()
            except (Deadline, Refused) as error:
                error.output = bytes(output)
                raise
            finally:
                end_group(child)
            until = time.monotonic() + REST_S
            while talks and time.monotonic() < until and reader.select(0):
                talks = heard()
        if clipped:
            output.extend(b"\n[output truncated]\n")
        return Process(child.returncode, bytes(output))


def reason_of(error):
    if isinstance(error, Refused):
        return str(error)
    if isinstance(error, OSError) and error.errno in (errno.ENOSPC, errno.EDQUOT):
        return DISK_FULL
    return "runner_error"


def output_of(error):
    said = getattr(error, "output", None)
    if isinstance(said, bytes):
        return said
    return f"{type(error).__name__}: {error}\n".encode("utf-8", "replace")


def named_tests(directory, name, beside=None):
    try:
        lines = read_file(directory, name).decode("utf-8").splitlines()
    except FileNotFoundError:
        return {}
    except (OSError, ValueError, Refused):
        return None
    groups = {}
    for target, _, test in (line.partition("\t") for line in lines):
        if target == "-" and beside is not None:
            beside.append(test)
            continue
        if not TARGET.fullmatch(target) or not NAME.fullmatch(test):
            return None
        groups.setdefault(target, {})[test] = None
    named = [test for tests in groups.values() for test in tests]
    if len(named) > MOST_NAMED or sum(len(test.encode()) for test in named) > MOST_NAMED_BYTES:
        return None
    return {target: list(tests) for target, tests in groups.items()}


def part_of(said):
    try:
        found = json.loads(b"".join(said.splitlines()[-1:]))
    except ValueError:
        return None
    if not isinstance(found, dict) or type(found.get("wide")) is not bool:
        return None
    lists = [found.get(key) for key in ("crates", "suites")]
    good = all(isinstance(names, list) and len(names) <= MOST_CRATES
               and all(isinstance(name, str) and CRATE.fullmatch(name) for name in names) for names in lists)
    return {**found, "all": found.get("all") is True} if good else None


def told(part):
    crates = part["crates"]
    said = "No crate's tests ran here."
    if crates:
        count = f"{len(crates)} crate{'s' if len(crates) > 1 else ''}"
        said = f"The tests of {count} ran here: {', '.join(crates)}." + (f" {OTHERS}" if not part.get("all") else "")
    wide = "This change can affect every crate.\n" if part["wide"] else ""
    return f"{said}\n{wide}".encode()


def section(title, names):
    return "\n".join(["", title, *names, ""]).encode() if names else b""


def cleared(output, beside):
    steps, mark, rows = output.rpartition(b"\nSummary:\n")
    names = set(re.findall(rb"(?m)^FAIL +\d+s +(rust-test|i?test:\S+)$", rows if mark else b"")) - set(map(str.encode, beside))
    for name in map(re.escape, names):
        steps = re.sub(rb"(?m)^FAIL(?= %s \d+s$)" % name, b"PASS", steps)
        rows = re.sub(rb"(?m)^FAIL(?= +\d+s +%s$)" % name, b"PASS", rows)
    return steps + mark + re.sub(rb"(?m)^(\d+) passed, (\d+) failed", lambda counts: b"%d passed, %d failed" % (
        int(counts[1]) + len(names), int(counts[2]) - len(names)), rows, count=1)


def programs_in(text):
    found, printed = [], False
    for line in text.splitlines():
        last = found[-1] if found else None
        begins = PROGRAM.fullmatch(line)
        if begins and not (printed and last.told != len(last.failed)):
            found.append(Program(begins.group(1)))
            printed = False
        elif last is None:
            continue
        elif line.startswith("test result: "):
            counts = COUNTS.match(line)
            last.told = int(counts.group(1)) if counts else None
        elif line.startswith("error: "):
            printed = False
        elif line == "failures:":
            printed = True
        elif not printed:
            end = END.fullmatch(line)
            last.failed += [end.group(1)] if end and end.group(2) == FAILED else []
            last.broken |= line.startswith("  process didn't exit successfully")
            if line.startswith(STARTED):
                found += [Program(line)] if last.crate else []
                found[-1].crate = line[len(STARTED):]
    return found


def ends_in(output, names):
    found = {}
    for end in map(END.fullmatch, output.decode("utf-8", "replace").partition("\nfailures:\n")[0].splitlines()):
        if end and end.group(1) in names:
            found.setdefault(end.group(1), set()).add(end.group(2))
    return found


def uncounted(failed, programs, narrowed):
    if failed == {} and programs == []:
        return []
    if failed is None or not programs:
        return [NO_LIST if programs else NO_PROGRAM]
    listed = Counter(name for names in failed.values() for name in names)
    left = Counter(name for program in programs for name in program.failed)
    left.subtract(listed)
    return [program.name for program in programs if program.broken or any(left[name] > 0 for name in program.failed)
            or program.told != len(program.failed) and (program.told is not None or program.crate or not narrowed)
            ] or [NO_LIST] * any(left.values())


def those(wanted, ends, fits):
    found = {target: [name for name in names if fits(ends[target].get(name))] for target, names in wanted.items()}
    return {target: names for target, names in found.items() if names}


def names_of(wanted, without):
    return [name for target, names in wanted.items() for name in names if name not in without.get(target, ())]


def git_args(*args):
    return [GIT, "-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false",
            "-c", "protocol.file.allow=always", "-c", "protocol.allow=never", *args]


def base_env(home, scratch):
    return {
        "HOME": str(home), "USER": pwd.getpwuid(os.getuid()).pw_name, "TMPDIR": str(scratch),
        "PATH": ":".join((str(home / ".cargo/bin"), *FLUTTER_PATHS, "/usr/bin", "/bin", "/usr/sbin", "/sbin")),
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": "/dev/null",
        "GIT_TERMINAL_PROMPT": "0", "GIT_LFS_SKIP_SMUDGE": "1", "LC_ALL": "C",
        "CARGO_INCREMENTAL": "0", "PYTHONNOUSERSITE": "1", "CI": "true",
        "FLUTTER_SUPPRESS_ANALYTICS": "true",
    }


def read_file(directory, name, limit=MAX_FILE):
    fd = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory)
    with os.fdopen(fd, "rb") as stream:
        meta = os.fstat(stream.fileno())
        if not stat.S_ISREG(meta.st_mode) or meta.st_nlink != 1 or meta.st_size > limit:
            raise Refused("runner_error")
        data = stream.read(limit + 1)
        if len(data) > limit:
            raise Refused("runner_error")
        return data


def validate(manifest, job):
    if not isinstance(manifest, dict) or not JOB.fullmatch(job) or manifest.get("job") != job:
        raise Refused("runner_error")
    sha, base = manifest.get("sha"), manifest.get("base")
    if (not all(isinstance(s, str) and SHA.fullmatch(s) for s in (sha, base))
            or len(sha) != len(base)):
        raise Refused("runner_error")
    timeout, kinds, lock = (manifest.get(k) for k in ("timeoutS", "kinds", "lock"))
    if (type(timeout) is not int or not 1 <= timeout <= MAX_TIMEOUT
            or not isinstance(kinds, list) or not kinds or len(kinds) > 5
            or not all(isinstance(k, str) and k in KINDS for k in kinds)
            or len(set(kinds)) != len(kinds) or ("self_test" in kinds and kinds != ["self_test"])
            or not isinstance(lock, dict) or set(lock) != set(LOCK_PATHS)
            or not all(h is None or (isinstance(h, str) and re.fullmatch("[0-9a-f]{64}", h))
                       for h in lock.values())):
        raise Refused("runner_error")
    test = manifest.get("test")
    if bool({"repro_main", "repro_branch"} & set(kinds)) != (test is not None):
        raise Refused("runner_error")
    if test is not None and (not isinstance(test, dict)
            or test.get("kind") not in ("cargo", "python", "flutter")
            or not all(isinstance(test.get(k), str) and TEST_PART.fullmatch(test[k])
                       for k in ("package", "filter"))):
        raise Refused("runner_error")


def cargo_filter(name):
    return ["--exact", name] if "::" in name else [name]


def cargo_results(output, name):
    qualified = "::" in name
    found = []
    for line in output.splitlines():
        if not line.startswith(b"test ") or b" ... " not in line:
            continue
        test, result = line[5:].split(b" ... ", 1)
        test = test.decode("utf-8", "replace")
        if test == name or (not qualified and test.endswith("::" + name)):
            found.append(result)
    return found


def lock_key(locks):
    content = json.dumps(locks, sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(content).hexdigest()


def lock_hashes(repo, revision, env, deadline, process):
    locks = {}
    for key, path in LOCK_PATHS.items():
        out = process(git_args("ls-tree", revision, "--", path), repo, env, deadline)
        if out.code:
            raise Refused("runner_error")
        if not out.output:
            locks[key] = None
            continue
        if not re.fullmatch(rb"100(?:644|755) blob [0-9a-f]+\t" + re.escape(path.encode()) + rb"\n",
                            out.output):
            raise Refused("needs_network")
        out = process(git_args("show", f"{revision}:{path}"), repo, env, deadline)
        if out.code or out.output.endswith(b"[output truncated]\n"):
            raise Refused("runner_error")
        locks[key] = hashlib.sha256(out.output).hexdigest()
    return locks


def put(directory, name, data):
    fd = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o640,
                 dir_fd=directory)
    with os.fdopen(fd, "wb") as stream:
        os.fchmod(stream.fileno(), 0o640)
        stream.write(data)


class Check:
    def __init__(self, job, folder, out, manifest, cache, scratch, home, process):
        self.job = job
        self.folder = folder
        self.out = out
        self.manifest = manifest
        self.cache = cache
        self.scratch = scratch
        self.home = home
        self.target = scratch / "target"
        self.failed = scratch / "note/failed.tsv"
        self.why = b""
        self.repo = scratch / "repo"
        self.env = base_env(home, scratch)
        self.process = process
        self.deadline = time.monotonic() + manifest["timeoutS"]
        self.steps = []
        self.script = scratch / SCRIPT
        self.part = None

    def call(self, argv, cwd=None, deadline=None):
        return self.process(argv, cwd or self.repo, self.env,
                            min(self.deadline, deadline) if deadline is not None else self.deadline)

    def git(self, *args, cwd=None, why="runner_error"):
        out = self.call(git_args(*args), cwd)
        if out.code or out.output.endswith(b"[output truncated]\n"):
            raise Refused(why)
        return out.output

    def step(self, name, status, output, start):
        log = name + ".log"
        if name.startswith("repro_"):
            test = self.manifest["test"]
            tail = output[-MAX_EVIDENCE:].decode("utf-8", "replace")
            output = json.dumps({"test": test["filter"], "package": test["package"], "kind": test["kind"],
                                 "result": status, "step": name, "output": tail},
                                separators=(",", ":")).encode()
        put(self.out, log, output[:MAX_OUTPUT].decode("utf-8", "replace").encode()[:MAX_OUTPUT]
            .decode("utf-8", "ignore").encode())
        self.steps.append({"name": name, "result": status,
                           "ms": max(0, int((time.monotonic() - start) * 1000)), "log": log})

    def self_test(self):
        start = time.monotonic()
        operator = pwd.getpwuid(self.folder.stat().st_uid)
        commands = [
            (["rustup", "run", "1.99.1", "rustc", "--version"], True),
            (["cargo", "deny", "--version"], True),
            ([sys.executable, "--version"], True),
            (["/usr/bin/curl", "--noproxy", "*", "--connect-timeout", "4", "--max-time", "5",
              "-sI", "https://github.com"], False),
            (["/bin/ls", operator.pw_dir], False),
        ]
        log = [f"User: {pwd.getpwuid(os.geteuid()).pw_name}\n".encode()]
        passed = True
        for command, should_pass in commands:
            try:
                result = self.call(command, self.scratch)
            except OSError:
                result = Process(-1, b"Tool unavailable\n")
            good = (result.code == 0) == should_pass and result.code >= 0
            passed &= good
            log.extend([command[0].encode() + (b" PASS\n" if good else b" FAIL\n"), result.output])
        self.step("self_test", "pass" if passed else "fail", b"".join(log), start)

    def take(self):
        bundle = self.folder / "code.bundle"
        meta = bundle.lstat()
        if not stat.S_ISREG(meta.st_mode) or meta.st_nlink != 1:
            raise Refused("runner_error")
        self.git("clone", "--no-checkout", "--no-tags", "--", str(bundle), str(self.repo),
                 cwd=self.scratch)
        for key in ("sha", "base"):
            ref = "head" if key == "sha" else "base"
            actual = self.git("rev-parse", "--verify", f"refs/remotes/origin/notchling-{ref}^{{commit}}",
                              why="head_moved").decode("ascii").strip()
            if actual != self.manifest[key]:
                raise Refused("head_moved")
        sha, base = self.manifest["sha"], self.manifest["base"]
        self.git("merge-base", "--is-ancestor", base, sha, why="head_moved")
        locks = self.manifest["lock"]
        for revision in {base, sha}:
            if lock_hashes(self.repo, revision, self.env, self.deadline, self.process) != locks:
                raise Refused("needs_network")
        ready = self.cache / lock_key(locks)
        try:
            if json.loads((ready / "locks.json").read_bytes()) != locks:
                raise Refused("needs_network")
        except (OSError, ValueError):
            raise Refused("needs_network") from None
        if locks["cargo"] and not (ready / "cargo-home/config.toml").is_file():
            raise Refused("needs_network")
        self.ready = ready

    def cargo_folder(self, cargo_home):
        cached_home = self.ready / "cargo-home"
        if not self.manifest["lock"]["cargo"]:
            return
        (cargo_home / "config.toml").symlink_to(cached_home / "config.toml")
        cached_db = cached_home / "advisory-dbs"
        if cached_db.is_dir():
            shutil.copytree(cached_db, cargo_home / "advisory-dbs",
                            symlinks=True, ignore=shutil.ignore_patterns("db.lock"))

    def offline(self, ready):
        return {
            "CARGO_NET_OFFLINE": "true", "PUB_CACHE": str(ready / "pub"), "NOTCHLING_CHECK_OFFLINE": "1",
            "NOTCHLING_CHECK_FLUTTER": "0" if "flutter" not in self.manifest["kinds"] else "1",
        }

    def save_scripts(self):
        base = self.manifest["base"]
        self.script.write_bytes(self.git("show", f"{base}:tools/{SCRIPT}"))
        for path in (HELPER, f"ci/{SCOPE}"):
            helper = self.call(git_args("show", f"{base}:tools/{path}"))
            if helper.code == 0:
                (self.script.parent / Path(path).name).write_bytes(helper.output)

    def prepare(self):
        self.take()
        cargo_home = self.scratch / "cargo-home"
        cargo_home.mkdir()
        self.failed.parent.mkdir()
        self.cargo_folder(cargo_home)
        self.env.update({
            **self.offline(self.ready), "CARGO_HOME": str(cargo_home), "RUSTUP_HOME": str(self.home / ".rustup"),
            "CARGO_TARGET_DIR": str(self.target), "NOTCHLING_CHECK_FAILED": str(self.failed),
            PROGRAMS: str(self.failed.with_name(PROGRAMS_FILE)),
        })
        self.save_scripts()
        self.checkout(self.manifest["sha"])

    def checkout(self, revision):
        self.git("checkout", "--force", "--detach", revision)
        self.git("clean", "-ffdx")

    def repro_main(self):
        base, sha = self.manifest["base"], self.manifest["sha"]
        line = self.git("rev-list", "--first-parent", "--reverse", f"{base}..{sha}",
                        why="repro_unclear").decode("ascii").splitlines()
        only_main = self.manifest["kinds"] == ["repro_main"]
        if len(line) < (1 if only_main else 2) or not SHA.fullmatch(line[0]):
            raise Refused("repro_unclear")
        parents = self.git("rev-list", "--parents", "-n", "1", line[0]).decode("ascii").split()
        if parents != [line[0], base]:
            raise Refused("repro_unclear")
        if lock_hashes(self.repo, line[0], self.env, self.deadline, self.process) != self.manifest["lock"]:
            raise Refused("needs_network")
        return line[0]

    def confined(self, argv, cwd=None):
        home = self.home
        reads = [home / ".cargo/bin", home / ".rustup/toolchains", home / ".rustup/settings.toml",
                 Path(self.env["PUB_CACHE"]).parent, Path("/opt/notchling/flutter")]
        private = self.scratch / "home"
        temp = self.scratch / "tmp"
        writes = [private, temp, self.target]
        phone = self.repo / "apps/flutter"
        if phone.is_dir():
            writes.extend([phone / ".dart_tool", phone / "build"])
        for path in writes:
            path.mkdir(parents=True, exist_ok=True)
        env = dict(self.env, HOME=str(private), TMPDIR=str(temp))
        return self.process(fenced(argv, writes=writes, reads=[*reads, self.repo]), cwd or self.repo, env,
                            self.deadline)

    def repro(self, kind, start):
        test = self.manifest["test"]
        main = kind == "repro_main"
        revision = self.repro_main() if main else self.manifest["sha"]
        self.checkout(revision)
        name = test["filter"]
        package = test["package"]
        is_cargo = test["kind"] == "cargo"
        if is_cargo:
            outcome = self.confined(["cargo", "test", "--offline", "--locked", "-p", package,
                                        "--", *cargo_filter(name)])
            markers = cargo_results(outcome.output, name)
        elif test["kind"] == "python":
            qualified = f"{package}.{name}"
            outcome = self.confined([sys.executable, "-m", "unittest", "-v", qualified])
            markers = [line.rsplit(b" ... ", 1)[1] for line in outcome.output.splitlines()
                       if line.startswith(name.split(".")[-1].encode() + b" (" + package.encode())
                       and b" ... " in line]
        else:
            phone = self.repo / "apps/flutter"
            self.flutter_preface(phone, confined=True)
            outcome = self.confined(["flutter", "test", "--no-pub", "--reporter", "json",
                                        "--plain-name", name, package], phone)
            markers = flutter_tests(outcome.output, name)
        valid = ((markers == [b"ok"] and outcome.code == 0)
                 or (markers == ([b"FAILED"] if is_cargo else [b"FAIL"])
                     and outcome.code == (101 if is_cargo else 1)))
        if not valid:
            self.step("repro_unclear", "fail", outcome.output, start)
            return
        result = "pass" if outcome.code == 0 else "fail"
        self.step(kind, result, f"{revision}\n".encode() + outcome.output, start)

    def flutter_preface(self, phone, confined=False):
        for folder in ("assets/viz/vendor", "assets/viz/fonts", "assets/models"):
            (phone / folder).mkdir(parents=True, exist_ok=True)
        (phone / "assets/models/ggml-small-q5_1.bin").touch()
        run = self.confined if confined else self.call
        fetched = run(["flutter", "pub", "get", "--offline", "--enforce-lockfile"], phone)
        if fetched.code:
            raise Refused("needs_network")

    def run_check(self, kind, start):
        self.checkout(self.manifest["sha"])
        if kind == "flutter":
            phone = self.repo / "apps/flutter"
            self.flutter_preface(phone)
            commands = [
                ["flutter", "gen-l10n"], git_args("diff", "--exit-code", "--", "lib/l10n"),
                ["flutter", "analyze", "--no-pub"], ["flutter", "test", "--no-pub"],
            ]
            combined = bytearray()
            for command in commands:
                outcome = self.call(command, phone)
                combined.extend(outcome.output)
                if outcome.code:
                    break
            self.step(kind, "pass" if outcome.code == 0 else "fail", bytes(combined), start)
            return
        for name in (self.failed.name, PROGRAMS_FILE):
            self.failed.with_name(name).unlink(missing_ok=True)
        self.narrow(kind, self.call)
        self.judge(kind, self.call(self.script_for(kind)), start)

    def narrow(self, kind, run):
        scope = self.script.parent / SCOPE
        script = self.script.read_bytes()
        if kind != "full" or not scope.is_file() or not all(word.encode() in script for word in (TESTS, PROGRAMS)):
            return
        ran = run([sys.executable, "-I", str(scope), "--check", "--base", self.manifest["base"]])
        part = part_of(ran.output) if ran.code == 0 else None
        if part is None:
            return
        (self.script.parent / ONLY_FILE).write_text(ONLY, encoding="utf-8")
        self.part = {name: part[name] for name in ("crates", "wide", *(["all"] if part["all"] else []))}
        self.env[TESTS] = self.only(part["crates"])[1] if part["crates"] else "0"
        self.env[SUITES] = " ".join(part["suites"]) or "0"

    def only(self, crates):
        run = ["/bin/sh", str(self.script.parent / ONLY_FILE), *crates, "--"]
        return ["--config", f"target.'cfg(all())'.runner={json.dumps(run, ensure_ascii=False)}"]

    def script_for(self, kind):
        mode = ["--changed", self.manifest["base"]] if kind == "docs" else ["--full"]
        return ["/bin/bash", str(self.script), *mode]

    def judge(self, kind, outcome, start, missing=()):
        part, code = self.part if kind == "full" else None, outcome.code
        output, good, named, note = outcome.output, code in (0, ONLY_TESTS), ([], []), b""
        beside = [] if code == ANY_STEP else None
        failed, programs = self.noted(kind, code, beside)
        absent = sorted(set(part["crates"] if part else ()) - {program.crate for program in programs or ()})
        if absent:
            good, note, part = False, section(NOT_STARTED, absent) if good else b"", None
        elif good or code == ANY_STEP:
            began = time.monotonic()
            try:
                well, named, note = self.excuse(failed, programs, code)
                output = cleared(output, beside or ()) if well and (good or beside) else output
            except (Deadline, Refused, OSError) as error:
                if good:
                    error.output = output if isinstance(error, Deadline) else output_of(error)
                    raise
                well, note = False, section(NOT_COMPARED, names_of(failed, {}))
            start += 0 if good else time.monotonic() - began
            good &= well
        head = told(part) if part else b""
        self.step(kind, "pass" if good else "fail",
                  head + output[:MAX_OUTPUT - len(head) - len(note)] + note, start)
        again, excused = named
        facts = {"again": again, "excused": excused if good else [], "missing": list(missing), "part": part}
        self.steps[-1].update({name: found for name, found in facts.items() if found})

    def notes(self):
        return open_job(self.failed.parent)

    def noted(self, kind, code, beside):
        notes = self.notes()
        try:
            failed = named_tests(notes, self.failed.name, beside)
            text = read_file(notes, PROGRAMS_FILE).decode("utf-8", "replace")
        except (OSError, Refused) as error:
            text = "" if isinstance(error, FileNotFoundError) else None
        finally:
            os.close(notes)
        ran = kind == "full" and code == 0 and self.env.get(TESTS) != "0"
        programs = programs_in(text or "") or (None if ran or text is None else [])
        return (failed or None) if code == ONLY_TESTS else failed, programs

    def afresh(self, run, revision, repo, *folders):
        steps = [["/bin/sh", "-c", EMPTIES, "sh", str(repo), *map(str, folders)],
                 git_args("checkout", "--force", "--detach", revision), git_args("clean", "-ffdx")]

        def clean(argv):
            for step in steps:
                done = run(step)
                if done.code:
                    return Process(-1, done.output)
            return run(argv)

        return clean

    def apart(self, revision):
        home, temp = self.scratch / "home", self.scratch / "tmp"
        env = {**self.env, "HOME": str(home), "TMPDIR": str(temp)}
        return self.afresh(lambda argv: self.process(argv, self.repo, env, self.deadline), revision, self.repo,
                           home, temp, self.target / "tmp")

    def on_base(self):
        return self.apart(self.manifest["base"])

    def on_change(self):
        return self.apart(self.manifest["sha"])

    def excuse(self, failed, programs, code):
        if code == 0 and PROGRAMS.encode() not in self.script.read_bytes():
            return True, ([], []), b""
        unclear = uncounted(failed, programs, self.part is not None)
        if unclear:
            return False, ([], []), section(UNCLEAR, unclear)
        left, run = failed, self.on_change() if failed else None
        for _ in range(MORE_TRIES):
            left = those(left, self.results(run, left), lambda end: end != "ok")
        found = self.failing(left)[0] if left else left
        again, excused, here = names_of(failed, left), names_of(found, {}), names_of(left, found)
        note = section(PASSED_AGAIN, again) + section(ON_BASE, excused) + section(ONLY_HERE, here)
        return not here, (again, excused), note

    def results(self, run, wanted):
        ends = {}
        for target, names in wanted.items():
            found = ends[target] = {}
            for some in [[name] for name in names] if len(names) <= FEW else [names]:
                ran = run(["cargo", "test", "--offline", "--locked", *self.target_words(target), "--", "--exact", *some])
                said = ends_in(ran.output, some)
                if ran.code == (101 if any(FAILED in both for both in said.values()) else 0):
                    found.update({name: both.pop() for name, both in said.items() if len(both) == 1})
        return ends

    def failing(self, wanted):
        run = self.on_base()
        first = self.results(run, wanted)
        once = those(wanted, first, lambda end: end == FAILED)
        twice = those(once, self.results(run, once), lambda end: end == FAILED)
        return twice, twice == once and not those(wanted, first, lambda end: end is None)

    def target_words(self, target):
        words = target.split()
        if self.part is None or words[0] != "-p":
            return words
        return [*self.only(words[1:2]), "--workspace", *words[2:]]

    def execute(self):
        kind = self.manifest["kinds"][0]
        start = time.monotonic()
        try:
            if kind == "self_test":
                self.self_test()
            else:
                self.prepare()
                for kind in self.manifest["kinds"]:
                    start = time.monotonic()
                    if kind.startswith("repro_"):
                        self.repro(kind, start)
                    else:
                        self.run_check(kind, start)
                    if self.steps[-1]["name"] == "repro_unclear":
                        break
        except Deadline as late:
            self.step(kind, "timeout", late.output, start)
        except Refused as error:
            if str(error) == TOO_BIG:
                name = "repro_unclear" if kind.startswith("repro_") else kind
                self.step(name, "fail", error.output[-MAX_EVIDENCE:] + GREW, start)
            else:
                self.step(str(error), "fail", error.output or self.why, start)
        except (OSError, ValueError, subprocess.SubprocessError) as error:
            self.step(reason_of(error), "fail", output_of(error), start)
        results = {s["name"]: s["result"] for s in self.steps}
        content = {"job": self.job, "sha": self.manifest["sha"], "steps": self.steps}
        if "repro_main" in results and "repro_branch" in results:
            content["repro"] = {"main": results["repro_main"], "branch": results["repro_branch"]}
        put(self.out, "result.json", json.dumps(content, separators=(",", ":")).encode())
        return content


def flutter_tests(output, name):
    tests, results = set(), []
    for line in output.splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if not isinstance(event, dict):
            continue
        if event.get("type") == "testStart" and event["test"].get("name") == name:
            tests.add(event["test"]["id"])
        if event.get("type") == "testDone" and event["testID"] in tests:
            result = event.get("result")
            if not event.get("skipped") and not event.get("hidden"):
                results.append({"success": b"ok", "failure": b"FAIL"}.get(result, b"ERROR"))
    return results


def scratch_folder():
    return tempfile.TemporaryDirectory(prefix="notchling-check-")


def run_job(job, root, cache, home, process=run_process):
    if not JOB.fullmatch(job):
        raise Refused("runner_error")
    folder = root / job
    flags = os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW
    job_fd = os.open(folder, flags)
    try:
        manifest = json.loads(read_file(job_fd, "check.json", 65536))
        validate(manifest, job)
        out = os.open("out", flags, dir_fd=job_fd)
        try:
            with scratch_folder() as scratch:
                return Check(job, folder, out, manifest, cache, Path(scratch), home, process).execute()
        finally:
            os.close(out)
    finally:
        os.close(job_fd)


def said(argv, result):
    return b"%s\n%s ended with %d\n" % (result.output, " ".join(argv[:3]).encode(), result.code)


def open_job(folder):
    return os.open(folder, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)


def prefetch(repo, cache, home, process=run_process, base=None, vendored=None):
    deadline = time.monotonic() + MAX_TIMEOUT
    with tempfile.TemporaryDirectory(prefix=".prefetch-", dir=cache) as temp:
        staging = Path(temp)
        tree = staging / "main"
        env = base_env(home, staging)

        def call(argv, cwd):
            result = process(argv, cwd, env, deadline)
            if result.code:
                raise Refused("prefetch_failed", said(argv, result))
            return result.output

        if base:
            env["HOME"] = str(staging)
        wanted = base or "refs/remotes/origin/main"
        main = call(git_args("rev-parse", "--verify", f"{wanted}^{{commit}}"), repo)
        revision = main.decode("ascii").strip()
        if not SHA.fullmatch(revision):
            raise Refused("prefetch_failed")
        locks = lock_hashes(repo, revision, env, deadline, process)
        destination = cache / lock_key(locks)
        cached = (destination / "locks.json").is_file()
        flutter = locks["pub"] and not base and shutil.which("flutter", path=env["PATH"])
        if cached and (not flutter or (destination / "pub").is_dir()):
            return destination
        call(git_args("clone", "--shared", "--no-checkout", "--", str(repo.resolve()), str(tree)), staging)
        call(git_args("checkout", "--detach", revision), tree)
        prepared = staging / "cache"
        prepared.mkdir()
        if locks["cargo"] and not cached:
            cargo_home = prepared / "cargo-home"
            cargo_home.mkdir()
            env["CARGO_HOME"] = str(cargo_home)
            env["RUSTUP_HOME"] = str(home / ".rustup")
            vendor = prepared / "vendor"
            config = vendored(vendor, tree, env, home, deadline, process) if vendored else None
            if config is None:
                config = call(["cargo", "vendor", "--locked", str(vendor)], tree)
            sources = SOURCES.search(config)
            config = config[sources.start():].decode("utf-8") if sources else ""
            (cargo_home / "config.toml").write_text(config.replace(str(prepared), str(destination)),
                                                     encoding="utf-8")
            if not base:
                call(["cargo", "deny", "--locked", "fetch", "db"], tree)
        pub = prepared / "pub"
        if flutter:
            pub.mkdir()
            env["PUB_CACHE"] = str(pub)
            call(["flutter", "pub", "get", "--enforce-lockfile"], tree / "apps/flutter")
        (prepared / "locks.json").write_text(json.dumps(locks), encoding="utf-8")
        for path in [prepared, *prepared.rglob("*")]:
            if not path.is_symlink():
                mode = stat.S_IMODE(path.stat().st_mode)
                path.chmod(mode | (0o050 if path.is_dir() or mode & 0o100 else 0o040))
        if not cached:
            try:
                prepared.rename(destination)
                return destination
            except OSError:
                if not (destination / "locks.json").is_file():
                    raise
        if pub.is_dir() and not (destination / "pub").is_dir():
            try:
                pub.rename(destination / "pub")
            except OSError:
                if not (destination / "pub").is_dir():
                    raise
        return destination


def main(argv=None):
    parser = argparse.ArgumentParser()
    parser.add_argument("job", nargs="?")
    parser.add_argument("--prefetch", type=Path, metavar="TRUSTED_CHECKOUT")
    args = parser.parse_args(argv)
    name = pwd.getpwuid(os.geteuid()).pw_name
    home = Path(pwd.getpwuid(os.geteuid()).pw_dir)
    try:
        if args.prefetch is not None and args.job is None and name != "notchling-agent" and os.geteuid() != 0:
            print(prefetch(args.prefetch, CACHE_ROOT, home))
        elif args.job is not None and args.prefetch is None and name == "notchling-agent":
            signal.signal(signal.SIGTERM, on_stop)
            run_job(args.job, DROP_ROOT, CACHE_ROOT, home)
        else:
            raise Refused("runner_error")
    except (Refused, Deadline, Stopped, OSError, ValueError, subprocess.SubprocessError) as error:
        if isinstance(error, Refused) and error.output:
            print(error.output[-4096:].decode("utf-8", "replace").rstrip(), file=sys.stderr)
        print(reason_of(error), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
