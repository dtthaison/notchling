#!/usr/bin/env python3
import argparse
import ctypes
import functools
import hashlib
import json
import os
import pwd
import secrets
import shutil
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_runner as runner  # noqa: E402
from check_runner import DISK_FULL, TOO_BIG, Check, Deadline, Refused, Stopped, git_args  # noqa: E402

XCODE_LINK = "/var/db/xcode_select_link"
PREFIXES = ("/opt/homebrew", "/usr/local")
PROGRAMS = ("bin", "Cellar", "opt", "lib")
DENY_TOOL = "cargo-deny"
TOOLCHAIN = "Toolchains/XcodeDefault.xctoolchain/usr/bin"
ROOM_PARTS = ("repo", "target", "home", "tmp", "cargo", "note")
STAGE_S = 600
WARM_S = 3600
WINDOWS = "x86_64-pc-windows-msvc"
SKIPS = {DENY_TOOL: "NOTCHLING_CHECK_DENY", WINDOWS: "NOTCHLING_CHECK_WINDOWS"}
LEAST_FREE = 15 * 1024**3
MOST_GROWN = 25 * 1024**3
MEASURE_S = 10
MEASURE_SHARE = 20
LOOK_EVERY = 1000
REGISTRY = "index.crates.io"
WARM_DAMAGED = "warm_damaged"
NOFOLLOW = 1
BAKED = b"# env-dep:"


def developer_folder(link=XCODE_LINK, known=runner.DEVELOPER[1:]):
    try:
        chosen = os.readlink(link)
    except OSError:
        chosen = None
    order = [chosen] if chosen in known else []
    order.extend(folder for folder in known if folder != chosen)
    return next((folder for folder in order if (Path(folder) / "usr/bin/git").is_file()), None)


def sdk_of(developer):
    if developer is None:
        return None
    inside = ("SDKs/MacOSX.sdk", "Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk")
    return next((str(Path(developer) / sdk) for sdk in inside if (Path(developer) / sdk).exists()), None)


def tool_path(home, developer):
    folders = [str(home / ".cargo/bin"), *(f"{prefix}/bin" for prefix in PREFIXES)]
    if developer:
        folders.extend(f"{developer}/{inside}" for inside in (TOOLCHAIN, "usr/bin"))
    return ":".join([*folders, "/usr/bin", "/bin", "/usr/sbin", "/sbin"])


class Box:
    def __init__(self, text, home, mark=None):
        self.text = text
        wanted = [*runner.DEVELOPER[1:], home / ".cargo/bin", home / ".rustup",
                  *(f"{prefix}/{part}" for prefix in PREFIXES for part in PROGRAMS)]
        self.reads = [Path(path) for path in wanted if os.path.exists(path)]
        if mark is not None:
            self.reads.append(mark)

    def fence(self, argv, writes, reads=()):
        args, rules, above = [runner.SANDBOX_EXEC], [self.text], set()
        for i, path in enumerate([*self.reads, *reads]):
            real = path.resolve()
            args.extend(["-D", f"R{i}={real}"])
            rules.append(f'(allow file-read* (subpath (param "R{i}")))')
            above.update([*real.parents, *path.parents, *([path] if real != path else [])])
        for i, path in enumerate(writes):
            args.extend(["-D", f"W{i}={path}"])
            rules.append(f'(allow file-read* file-write* (subpath (param "W{i}")))')
            rules.append(f'(deny file-write-unlink (literal (param "W{i}")))')
            above.update(path.parents)
        for i, path in enumerate(sorted(above)):
            args.extend(["-D", f"A{i}={path}"])
            rules.append(f'(allow file-read-metadata (literal (param "A{i}")))')
        rules.append("(deny file-write-flags file-write-acl file-write-setugid)")
        return [*args, "-p", "\n".join(rules), *argv]


def copy_tree(source, dest):
    if not stat.S_ISDIR(source.lstat().st_mode):
        raise Refused("runner_error")
    clone = getattr(ctypes.CDLL(None, use_errno=True), "clonefile", None)
    if clone is not None:
        clone.argtypes = [ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint32]
        if clone(os.fsencode(source), os.fsencode(dest), NOFOLLOW) == 0:
            return
    shutil.copytree(source, dest, symlinks=True)


def free_bytes(folder):
    disk = os.statvfs(folder)
    return disk.f_bavail * disk.f_frsize


def files_in(folder, each=lambda: None):
    for at, _, names in os.walk(folder):
        each()
        for name in names:
            each()
            try:
                yield os.lstat(os.path.join(at, name))
            except OSError:
                continue


def size_of(folder, each=lambda: None):
    seen, size = set(), 0
    for meta in files_in(folder, each):
        if meta.st_nlink > 1:
            if (meta.st_dev, meta.st_ino) in seen:
                continue
            seen.add((meta.st_dev, meta.st_ino))
        size += meta.st_blocks * 512
    return size


class Disk:
    def __init__(self, folders, free=free_bytes, most=MOST_GROWN, clock=time.monotonic):
        self.folders = folders
        self.free = free
        self.most = most
        self.clock = clock
        self.copied = 0
        self.passed = 0
        self.next = clock()

    def forgive(self, folder):
        self.copied += size_of(folder)

    def full(self):
        return self.free(self.folders[0]) < LEAST_FREE

    def each(self):
        self.passed += 1
        if self.passed % LOOK_EVERY == 0 and self.full():
            raise Refused(DISK_FULL)

    def look(self):
        if self.full():
            return DISK_FULL
        began = self.clock()
        if began < self.next:
            return None
        try:
            grown = sum(size_of(folder, self.each) for folder in self.folders) - self.copied
        except Refused as error:
            return str(error)
        ended = self.clock()
        self.next = ended + max(MEASURE_S, (ended - began) * MEASURE_SHARE)
        return TOO_BIG if grown > self.most else None


def count_of(folder):
    found = [meta.st_size for part in ("repo", "target") for meta in files_in(folder / part)]
    return {"files": len(found), "bytes": sum(found)}


def seal(folder, at):
    (folder / "made.json").write_text(json.dumps({"at": at, **count_of(folder)}), encoding="utf-8")


def whole(folder):
    try:
        made = json.loads((folder / "made.json").read_bytes())
    except (OSError, ValueError):
        return False
    return isinstance(made, dict) and all(made.get(name) == found for name, found in count_of(folder).items())


def reachable(host=REGISTRY):
    try:
        with socket.create_connection((host, 443), 5):
            return True
    except OSError:
        return False


def prints_of(found):
    unit = found.parent.parent
    if (unit / "fingerprint").is_dir():
        return [unit / "fingerprint"]
    name = found.stem if found.suffix == ".d" else found.parent.name
    kept = next((up / ".fingerprint" for up in found.parents if (up / ".fingerprint").is_dir()), None)
    return list(kept.glob(f"*-{name.rsplit('-', 1)[-1]}")) if kept else []


def forget_old_place(target, at):
    old, repo = os.fsencode(at), os.fsencode(f"{at}/repo")
    for folder, _, files in os.walk(target):
        for name in files:
            found = Path(folder) / name
            if name.endswith(".d"):
                stale = any(line.startswith(BAKED) and old in line for line in found.read_bytes().splitlines())
            elif name in ("output", "stdout"):
                stale = repo in found.read_bytes()
            else:
                continue
            if stale:
                for prints in prints_of(found):
                    shutil.rmtree(prints)


class Room:
    def __init__(self, folder):
        folder.mkdir()
        self.folder = folder = folder.resolve()
        for part in ROOM_PARTS[2:]:
            (folder / part).mkdir()
        self.repo, self.target, self.home, self.tmp, self.cargo, note = (folder / p for p in ROOM_PARTS)
        self.writes = [folder / part for part in ROOM_PARTS]
        self.listed = note / "failed.tsv"
        self.note = runner.open_job(note)


class Here(Check):
    def __init__(self, folder, out, manifest, options, process):
        folder = folder.resolve()
        place = folder / f"run-{secrets.token_hex(8)}"
        scratch = place / "own"
        super().__init__(manifest["job"], folder, out, manifest, options.cache, scratch, options.home, process)
        self.options = options
        self.box = Box(options.box.read_text(encoding="utf-8"), options.home, options.mark)
        self.rooms = place / "rooms"
        self.scripts = place / "scripts"
        self.script = self.scripts / runner.SCRIPT
        for path in (place, scratch, scratch / "home", scratch / "tmp", self.rooms, self.scripts):
            path.mkdir()
        self.disk = Disk([place])
        self.raw = process or self.watched
        self.process = self.git_box
        self.deadline = time.monotonic() + STAGE_S
        self.count = 0
        self.at = None
        self.change = None
        developer = developer_folder()
        self.env.update({"HOME": str(scratch / "home"), "TMPDIR": str(scratch / "tmp"),
                         "PATH": tool_path(options.home, developer),
                         "RUSTUP_HOME": str(options.home / ".rustup"),
                         "CARGO_BUILD_JOBS": str(options.jobs), "RUST_TEST_THREADS": str(options.jobs)})
        sdk = sdk_of(developer)
        self.env.update({name: value for name, value in (("DEVELOPER_DIR", developer), ("SDKROOT", sdk)) if value})
        try:
            self.why = (folder / "fetch.log").read_bytes()
        except OSError:
            pass

    def watched(self, argv, cwd, env, deadline):
        return runner.run_process(argv, cwd, env, deadline, watch=self.disk.look,
                                  limits=runner.limits_for(runner.own_processes()))

    def git_box(self, argv, cwd, env, deadline):
        argv = self.box.fence(argv, [self.scratch], [self.folder / "code.bundle"])
        return self.raw(argv, cwd, env, deadline)

    def inside(self, room, argv, cwd=None):
        env = {**self.env, "HOME": str(room.home), "TMPDIR": str(room.tmp), "CARGO_HOME": str(room.cargo),
               "CARGO_TARGET_DIR": str(room.target), "NOTCHLING_CHECK_FAILED": str(room.listed)}
        reads = [self.repo, self.scripts, self.ready]
        return self.raw(self.box.fence(argv, room.writes, reads), cwd or room.repo, env, self.deadline)

    def prepare(self):
        self.take()
        self.save_scripts()
        self.env.update(self.offline(self.ready))
        self.env["PUB_CACHE"] = str(self.ready / "pub")
        self.warm = self.options.warm / self.warm_key()

    def warm_key(self):
        toolchain = self.scratch / "toolchain"
        toolchain.mkdir()
        parts = [runner.lock_key(self.manifest["lock"])]
        for name in ("rust-toolchain.toml", "rust-toolchain"):
            shown = self.call(git_args("show", f"{self.manifest['base']}:{name}"))
            if shown.code == 0:
                (toolchain / name).write_bytes(shown.output)
                parts.append(shown.output.decode("utf-8", "replace"))
        if self.manifest["lock"]["cargo"]:
            parts.append(self.call(["rustc", "-vV"], toolchain).output.decode("utf-8", "replace"))
        return hashlib.sha256(json.dumps(parts).encode()).hexdigest()

    def room(self, revision, folder=None, warm=None):
        self.deadline = time.monotonic() + STAGE_S
        self.count += 1
        room = Room(folder or self.rooms / f"{self.count}-{secrets.token_hex(8)}")
        self.cargo_folder(room.cargo)

        def git(*args, cwd=None):
            done = self.inside(room, git_args(*args), cwd)
            if done.code:
                raise Refused("runner_error" if warm is None else WARM_DAMAGED, done.output)

        if warm is not None:
            place = self.copy_warm(warm, room)
            self.inside(room, git_args("update-index", "-q", "--refresh"))
            git("fetch", "--no-tags", "--", str(self.repo), "+refs/remotes/origin/*:refs/remotes/origin/*")
        else:
            room.repo.mkdir()
            room.target.mkdir()
            git("clone", "--no-checkout", "--no-tags", "--", str(self.repo), str(room.repo), cwd=room.tmp)
            git("fetch", "--no-tags", "--", str(self.repo), "+refs/remotes/origin/*:refs/remotes/origin/*")
        git("checkout", "--force", "--detach", revision)
        git("clean", "-ffdx")
        if warm is not None:
            forget_old_place(room.target, place)
        self.deadline = time.monotonic() + self.manifest["timeoutS"]
        return room

    def copy_warm(self, warm, room):
        try:
            place = json.loads((warm / "made.json").read_bytes())["at"]
            for part in ("repo", "target"):
                copy_tree(warm / part, room.folder / part)
        except (OSError, ValueError, KeyError, TypeError, Refused, shutil.Error) as error:
            if runner.reason_of(error) == DISK_FULL:
                raise
            raise Refused(WARM_DAMAGED, runner.output_of(error) or b"The base is not a folder\n") from None
        self.disk.forgive(room.folder)
        return place

    def warmed(self):
        return self.warm if (self.warm / "made.json").is_file() else None

    def own_room(self, revision):
        warm = self.warmed()
        if warm is None:
            self.disk.most += MOST_GROWN
        return self.room(revision, warm=warm)

    def checkout(self, revision):
        self.at = self.own_room(revision)
        return self.at

    def confined(self, argv, cwd=None):
        return self.inside(self.at, argv, cwd)

    def missing(self, kind):
        docs = kind == "docs"
        if not self.manifest["lock"]["cargo"] or docs and not self.tested(kind):
            return []
        lacks = [] if docs or shutil.which(DENY_TOOL, path=self.env["PATH"]) else [DENY_TOOL]
        targets = self.inside(self.change, ["rustup", "target", "list", "--installed"])
        if targets.code or WINDOWS.encode() not in targets.output.split():
            lacks.append(WINDOWS)
        return lacks

    def run_check(self, kind, start):
        self.change = self.checkout(self.manifest["sha"])
        missing = self.missing(kind)
        self.env.update({SKIPS[lacked]: "0" for lacked in missing})
        start = time.monotonic()
        self.judge(kind, self.inside(self.change, self.script_for(kind)), start, missing)

    def listed(self):
        return runner.named_tests(self.change.note, self.change.listed.name)

    def on_base(self):
        base = self.own_room(self.manifest["base"])
        return lambda argv: self.inside(base, argv)

    def on_change(self):
        self.deadline = time.monotonic() + self.manifest["timeoutS"]
        return lambda argv: self.inside(self.change, argv)


def options_of(args):
    return argparse.Namespace(cache=args.cache, warm=args.warm, home=args.home, jobs=args.jobs, box=args.box,
                              mark=args.mark)


def read_manifest(folder):
    job = runner.open_job(folder)
    try:
        manifest = json.loads(runner.read_file(job, "check.json", 65536))
    finally:
        os.close(job)
    runner.validate(manifest, manifest.get("job") if isinstance(manifest, dict) else "")
    return manifest


def with_out(folder, options, process, use):
    folder = folder.resolve()
    manifest = read_manifest(folder)
    out = runner.open_job(folder / "out")
    try:
        return use(Here(folder, out, manifest, options, process))
    finally:
        os.close(out)


def check_here(folder, options, process=None):
    return with_out(folder, options, process, lambda here: here.execute())


def warm_here(folder, options, process=None):
    return with_out(folder, options, process, make_warm)


def make_warm(here):
    here.prepare()
    if not here.manifest["lock"]["cargo"]:
        return {"warm": None, "made": False}
    if here.warmed() and whole(here.warm):
        return {"warm": here.warm.name, "made": False}
    if here.warm.exists():
        (here.warm / "made.json").unlink(missing_ok=True)
        shutil.rmtree(here.warm)
    staging = here.options.warm / f".{secrets.token_hex(16)}"
    here.disk.folders.append(staging)
    room = here.room(here.manifest["base"], folder=staging)
    here.deadline = time.monotonic() + WARM_S
    built = ["--offline", "--locked", "--workspace"]
    for command in (["cargo", "test", *built, "--no-run"], ["cargo", "clippy", *built, "--all-targets"]):
        done = here.inside(room, command)
        if done.code and command[1] == "test":
            raise Refused("base_unbuilt", runner.said(command, done))
    for part in ("home", "tmp", "cargo", "note"):
        shutil.rmtree(staging / part, ignore_errors=True)
    seal(staging, str(staging.resolve()))
    staging.rename(here.warm)
    return {"warm": here.warm.name, "made": True}


def fetch_here(folder, cache, home, process=None):
    process = process or functools.partial(runner.run_process, watch=Disk([cache]).look)
    manifest = read_manifest(folder)
    ready = cache / runner.lock_key(manifest["lock"])
    denies = shutil.which(DENY_TOOL, path=tool_path(home, None))
    if (ready / "locks.json").is_file():
        if not denies or not manifest["lock"]["cargo"] or (ready / "cargo-home/advisory-dbs").is_dir():
            return ready
        shutil.rmtree(ready)
    with tempfile.TemporaryDirectory(prefix=".clone-", dir=cache) as temp:
        repo = Path(temp) / "repo"
        env = dict(runner.base_env(home, temp), HOME=temp)
        cloned = process(git_args("clone", "--no-checkout", "--no-tags", "--", str(folder / "code.bundle"),
                                  str(repo)), Path(temp), env, time.monotonic() + runner.MAX_TIMEOUT)
        if cloned.code:
            raise Refused("prefetch_failed", runner.said(["git", "clone"], cloned))
        return runner.prefetch(repo, cache, home, process, manifest["base"])


def main(argv=None):
    parser = argparse.ArgumentParser()
    parser.add_argument("step", choices=("fetch", "warm", "check"))
    for option in ("--job", "--cache", "--warm", "--home", "--box", "--mark"):
        parser.add_argument(option, type=Path, required=True)
    for option in ("--jobs", "--parent"):
        parser.add_argument(option, type=int, required=True)
    args = parser.parse_args(argv)
    try:
        if os.geteuid() == 0 or pwd.getpwuid(os.geteuid()).pw_name == "notchling-agent":
            raise Refused("runner_error")
        signal.signal(signal.SIGTERM, runner.on_stop)
        runner.follow(args.parent)
        if args.step == "fetch":
            fetch_here(args.job, args.cache, args.home)
        else:
            step = check_here if args.step == "check" else warm_here
            print(json.dumps(step(args.job, options_of(args)), separators=(",", ":")))
    except (Refused, Deadline, Stopped, OSError, ValueError, subprocess.SubprocessError) as error:
        output = runner.output_of(error)
        if output:
            print(output[-4096:].decode("utf-8", "replace").rstrip(), file=sys.stderr)
        reason = "timeout" if isinstance(error, Deadline) else runner.reason_of(error)
        if args.step == "fetch" and reason in ("prefetch_failed", "timeout") and not reachable():
            reason = "offline"
        print(reason, file=sys.stderr)
        return 3 if isinstance(error, Deadline) else 1
    return 0


if __name__ == "__main__":
    runner.GIT = runner.own_git()
    sys.exit(main())
