#!/usr/bin/env python3
import argparse
import ctypes
import functools
import hashlib
import json
import os
import pwd
import resource
import secrets
import shutil
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_runner as runner  # noqa: E402
from check_runner import DISK_FULL, TOO_BIG, Check, Deadline, Refused, Stopped, git_args  # noqa: E402

XCODE_LINK = "/var/db/xcode_select_link"
DEVELOPER = ("/var/db/xcode_select_link", "/Library/Developer/CommandLineTools",
             "/Applications/Xcode.app/Contents/Developer")
PREFIXES = ("/opt/homebrew", "/usr/local")
PROGRAMS = ("bin", "Cellar", "opt", "lib")
DENY_TOOL = "cargo-deny"
ADVISORIES = "advisory-db"
DATABASES = "cargo-home/advisory-dbs"
ADVISED = "advisories.ok"
UNADVISED = "advisories.log"
FRESH_S = 86400
ADVISED_S = 7 * 86400
ADVISORY_S = 300
ENDING_S = 5
READS = b"file-read-data"
BY_PATH = 1
TOOLCHAIN = "Toolchains/XcodeDefault.xctoolchain/usr/bin"
OPENED = ("/dev/fd", "/private/var/select/developer_dir")
APP_PARTS = ("SharedFrameworks", "Frameworks", "Info.plist")
GIT_PARTS = ("libexec", "share")
ROOM_PARTS = ("repo", "target", "home", "cargo", "note")
CRATES = ":(glob)crates/*/**"
STAGE_S = 600
WARM_S = 3600
WINDOWS = "x86_64-pc-windows-msvc"
SKIPS = {DENY_TOOL: "NOTCHLING_CHECK_DENY", ADVISORIES: "NOTCHLING_CHECK_ADVISORIES",
         WINDOWS: "NOTCHLING_CHECK_WINDOWS"}
LEAST_FREE = 8 * 1024**3
MOST_GROWN = 25 * 1024**3
MEASURE_S = 10
MEASURE_SHARE = 20
LOOK_EVERY = 1000
MOST_FILE_BYTES = 4 * 1024**3
MOST_OPEN = 4096
MORE_PROCESSES = 1024
OF_THIS_USER = 5
REGISTRY = "index.crates.io"
WARM_DAMAGED = "warm_damaged"
NOFOLLOW = 1
MOST_KNOWN = 20
BAKED = b"# env-dep:"
LEFT_OUT = b"No advisory database from the last 7 days is here, so cargo deny left the advisories out:\n"


def follow(parent, every=1.0, alive=None):
    alive = alive or (lambda: os.getppid() == parent)

    def watch():
        while alive():
            time.sleep(every)
        os.kill(os.getpid(), signal.SIGTERM)

    threading.Thread(target=watch, daemon=True).start()


def own_git(folders=DEVELOPER):
    found = (Path(folder) / "usr/bin/git" for folder in folders)
    return next((str(git) for git in found if git.is_file()), runner.GIT)


def developer_folder(link=XCODE_LINK, known=DEVELOPER[1:]):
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


def app_reads(developer):
    inside = Path(developer or "")
    contents = inside.parent
    if (contents.name, inside.name) != ("Contents", "Developer") or contents.parent.suffix != ".app":
        return []
    return [contents / part for part in APP_PARTS]


def tool_path(home, developer):
    folders = [str(home / ".cargo/bin"), *(f"{prefix}/bin" for prefix in PREFIXES)]
    if developer:
        folders.extend(f"{developer}/{inside}" for inside in (TOOLCHAIN, "usr/bin"))
    return ":".join([*folders, "/usr/bin", "/bin", "/usr/sbin", "/sbin"])


class Box:
    def __init__(self, text, home, mark=None, developer=None):
        self.text = text
        wanted = [*DEVELOPER[1:], *app_reads(developer), home / ".cargo/bin", home / ".rustup",
                  *(f"{prefix}/{part}" for prefix in PREFIXES for part in PROGRAMS)]
        self.reads = [Path(path) for path in wanted if os.path.exists(path)]
        if mark is not None:
            self.reads.append(mark)

    def fence(self, argv, writes, reads=(), sockets=()):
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
        rules.extend(f'(allow file-read* (literal "{path}"))' for path in OPENED)
        if sockets:
            rules.append("(allow system-socket (socket-domain AF_UNIX))")
        for i, path in enumerate(sockets):
            args.extend(["-D", f"S{i}={path}"])
            rules.append(f'(allow network-bind (local unix-socket (subpath (param "S{i}"))))')
            rules.append(f'(allow network-outbound (remote unix-socket (subpath (param "S{i}"))))')
        rules.append("(deny file-write-acl file-write-setugid)")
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


def own_processes():
    if sys.platform != "darwin":
        return None
    listing = ctypes.CDLL(None).proc_listpids
    listing.argtypes = [ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p, ctypes.c_int]
    room = (ctypes.c_int * 65536)()
    found = listing(OF_THIS_USER, os.getuid(), room, ctypes.sizeof(room)) // ctypes.sizeof(ctypes.c_int)
    return room[:found] if found > 0 else None


def limits_for(own):
    wanted = [(resource.RLIMIT_FSIZE, MOST_FILE_BYTES), (resource.RLIMIT_NOFILE, MOST_OPEN)]
    if own is not None:
        wanted.append((resource.RLIMIT_NPROC, len(own) + MORE_PROCESSES))

    def lower():
        for kind, most in wanted:
            soft, hard = (most if now == resource.RLIM_INFINITY else min(most, now)
                          for now in resource.getrlimit(kind))
            resource.setrlimit(kind, (soft, hard))

    return lower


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


def advised(ready, within):
    try:
        return (ready / ADVISED).stat().st_mtime >= time.time() - within and any((ready / DATABASES).iterdir())
    except OSError:
        return False


def may_read(pid, path):
    ask = ctypes.CDLL(None).sandbox_check
    ask.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int]
    return ask(pid, READS, BY_PATH, ctypes.c_char_p(os.fsencode(path))) == 0


def still_boxed(pids, mark, closed):
    can_tell = pids is not None and all(may_read(os.getpid(), path) for path in (mark, closed))
    return not can_tell or any(may_read(pid, mark) and not may_read(pid, closed) for pid in pids)


def link_git(programs, developer):
    programs.mkdir()
    if developer:
        for part, link in (("bin/git", programs / "git"), *((part, programs.parent / part) for part in GIT_PARTS)):
            link.symlink_to(f"{developer}/usr/{part}")
    return programs


class Room:
    def __init__(self, folder, tmp):
        folder.mkdir()
        tmp.mkdir(mode=0o700)
        self.folder = folder = folder.resolve()
        for part in ROOM_PARTS[2:]:
            (folder / part).mkdir()
        self.tmp = tmp.resolve()
        self.repo, self.target, self.home, self.cargo, note = (folder / p for p in ROOM_PARTS)
        self.writes = [*(folder / part for part in ROOM_PARTS), self.tmp]
        self.listed = note / "failed.tsv"
        self.note = runner.open_job(note)


class Here(Check):
    def __init__(self, folder, out, manifest, options, process):
        folder = folder.resolve()
        place = folder / f"run-{secrets.token_hex(8)}"
        scratch = place / "own"
        super().__init__(manifest["job"], folder, out, manifest, options.cache, scratch, options.home, process)
        self.options = options
        developer = developer_folder()
        self.box = Box(options.box.read_text(encoding="utf-8"), options.home, options.mark, developer)
        self.short = options.short.resolve()
        self.rooms = place / "rooms"
        self.scripts = place / "scripts"
        self.script = self.scripts / runner.SCRIPT
        for path in (place, scratch, scratch / "home", scratch / "tmp", self.rooms, self.scripts):
            path.mkdir()
        programs = link_git(self.scripts / "bin", developer)
        self.disk = Disk([place, self.short])
        self.raw = process or self.watched
        self.process = self.git_box
        self.deadline = time.monotonic() + STAGE_S
        self.count = 0
        self.at = None
        self.change = None
        self.alone = False
        self.env.update({"HOME": str(scratch / "home"), "TMPDIR": str(scratch / "tmp"),
                         "PATH": f"{programs}:{tool_path(options.home, developer)}",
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
                                  limits=limits_for(own_processes()))

    def git_box(self, argv, cwd, env, deadline):
        argv = self.box.fence(argv, [self.scratch], [self.folder / "code.bundle", self.scripts])
        return self.raw(argv, cwd, env, deadline)

    def inside(self, room, argv, cwd=None):
        env = {**self.env, "HOME": str(room.home), "TMPDIR": str(room.tmp), "CARGO_HOME": str(room.cargo),
               "CARGO_TARGET_DIR": str(room.target), "NOTCHLING_CHECK_FAILED": str(room.listed),
               runner.PROGRAMS: str(room.listed.with_name(runner.PROGRAMS_FILE))}
        reads = [self.repo, self.scripts, self.ready]
        fenced = self.box.fence(argv, room.writes, reads, sockets=room.writes)
        return self.raw(fenced, cwd or room.repo, env, self.deadline)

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
        room = Room(folder or self.rooms / f"{self.count}-{secrets.token_hex(8)}",
                    self.short / str(len(os.listdir(self.short))))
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
        change = f"{self.manifest['base']}...{self.manifest['sha']}"
        if not self.manifest["lock"]["cargo"] or docs and not self.git("diff", "--name-only", change, "--", CRATES):
            return []
        lacks = []
        if not docs and not shutil.which(DENY_TOOL, path=self.env["PATH"]):
            lacks.append(DENY_TOOL)
        elif not docs and not advised(self.ready, ADVISED_S):
            lacks.append(ADVISORIES)
        targets = self.inside(self.change, ["rustup", "target", "list", "--installed"])
        if targets.code or WINDOWS.encode() not in targets.output.split():
            lacks.append(WINDOWS)
        return lacks

    def run_check(self, kind, start):
        self.change = self.checkout(self.manifest["sha"])
        missing = self.missing(kind)
        self.env.update({SKIPS[lacked]: "0" for lacked in missing})
        start = time.monotonic()
        self.narrow(kind, lambda argv: self.inside(self.change, argv))
        ran = self.inside(self.change, self.script_for(kind))
        if ADVISORIES in missing:
            ran.output = LEFT_OUT + self.unadvised() + b"\n" + ran.output
        self.judge(kind, ran, start, missing)

    def unadvised(self):
        try:
            return (self.ready / UNADVISED).read_bytes()[-runner.MAX_EVIDENCE:]
        except OSError:
            return b""

    def notes(self):
        return os.dup(self.change.note)

    def all_ended(self):
        until = time.monotonic() + ENDING_S
        while still_boxed(own_processes(), self.options.mark, self.options.home):
            if time.monotonic() >= until:
                return False
            time.sleep(0.05)
        return True

    def on_base(self):
        self.alone = self.all_ended()
        return self.in_room(self.own_room(self.manifest["base"]), self.manifest["base"])

    def on_change(self):
        self.deadline = time.monotonic() + self.manifest["timeoutS"]
        return self.in_room(self.change, self.manifest["sha"])

    def in_room(self, room, revision):
        return self.afresh(lambda argv: self.inside(room, argv), revision, room.repo, room.home, room.tmp,
                           room.target / "tmp")

    def failing(self, wanted):
        found = self.known(wanted)
        if found is not None:
            return found, False
        found, sure = super().failing(wanted)
        if sure and self.alone:
            self.know(wanted, found)
        return found, sure

    def answer(self, wanted):
        files = (runner.__file__, __file__, self.options.box)
        version = [hashlib.sha256(Path(file).read_bytes()).hexdigest() for file in files]
        tests = sorted((target, sorted(names)) for target, names in wanted.items())
        key = json.dumps([self.manifest["base"], self.warm.name, tests, version])
        return f"{hashlib.sha256(key.encode()).hexdigest()}.json"

    def known(self, wanted):
        try:
            name, folder = self.answer(wanted), runner.open_job(self.options.known)
            try:
                if not 0 <= time.time() - os.lstat(name, dir_fd=folder).st_mtime < FRESH_S:
                    return None
                found = json.loads(runner.read_file(folder, name))
            finally:
                os.close(folder)
        except (OSError, ValueError, Refused):
            return None
        good = isinstance(found, dict) and all(
            target in wanted and isinstance(names, list) and all(name in wanted[target] for name in names)
            for target, names in found.items())
        return found if good else None

    def know(self, wanted, found):
        folder = self.options.known
        fresh = folder / f".{secrets.token_hex(8)}"
        try:
            folder.mkdir(mode=0o700, exist_ok=True)
            fresh.write_text(json.dumps(found), encoding="utf-8")
            fresh.replace(folder / self.answer(wanted))
            kept = sorted(folder.iterdir(), key=lambda file: file.lstat().st_mtime, reverse=True)
            for old in kept[MOST_KNOWN:]:
                old.unlink()
        except OSError:
            fresh.unlink(missing_ok=True)


def options_of(args):
    return argparse.Namespace(cache=args.cache, warm=args.warm, home=args.home, jobs=args.jobs, box=args.box,
                              mark=args.mark, short=args.short, known=args.known)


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
    for left in (*(staging / part for part in ROOM_PARTS[2:]), room.tmp):
        shutil.rmtree(left, ignore_errors=True)
    seal(staging, str(staging.resolve()))
    staging.rename(here.warm)
    return {"warm": here.warm.name, "made": True}


def own_vendor(vendor, tree, env, home, deadline, process):
    links = [(home / ".cargo" / name, Path(env["CARGO_HOME"]) / name) for name in ("registry", "git")]
    links = [(source, link) for source, link in links if source.is_dir()]
    for source, link in links:
        link.symlink_to(source)
    done = process(["cargo", "vendor", "--offline", "--locked", str(vendor)], tree, env, deadline)
    for _, link in links:
        link.unlink()
    if done.code == 0:
        return done.output
    shutil.rmtree(vendor, ignore_errors=True)
    return None


def fetch_here(folder, cache, home, process=None):
    process = process or functools.partial(runner.run_process, watch=Disk([cache]).look)
    manifest = read_manifest(folder)
    ready = cache / runner.lock_key(manifest["lock"])
    kept = (ready / "locks.json").is_file()
    denies = manifest["lock"]["cargo"] and shutil.which(DENY_TOOL, path=tool_path(home, None))
    asks = denies and not advised(ready, FRESH_S)
    if kept and not asks:
        return ready
    with tempfile.TemporaryDirectory(prefix=".clone-", dir=cache) as temp:
        repo = Path(temp) / "repo"
        env = dict(runner.base_env(home, temp), HOME=temp)
        env["PATH"] = f"{link_git(Path(temp) / 'bin', developer_folder())}:{env['PATH']}"
        cloned = process(git_args("clone", "--no-checkout", "--no-tags", "--", str(folder / "code.bundle"),
                                  str(repo)), Path(temp), env, time.monotonic() + runner.MAX_TIMEOUT)
        if cloned.code:
            raise Refused("prefetch_failed", runner.said(["git", "clone"], cloned))
        if not kept:
            ready = runner.prefetch(repo, cache, home, process, manifest["base"], own_vendor)
        if asks:
            env["RUSTUP_HOME"] = str(home / ".rustup")
            fetch_advisories(repo, Path(temp) / "fetched", ready, manifest["base"], env, process)
    return ready


def fetch_advisories(repo, fetched, ready, base, env, process):
    cargo_home = fetched / "cargo-home"
    cargo_home.mkdir(parents=True)
    env, deadline, why = {**env, "CARGO_HOME": str(cargo_home)}, time.monotonic() + ADVISORY_S, b""
    try:
        for argv in (git_args("checkout", "--force", "--detach", base), ["cargo", "deny", "--locked", "fetch", "db"]):
            done = process(argv, repo, env, deadline)
            if done.code:
                why = runner.said(argv, done)
                break
    except Deadline as late:
        why = late.output + b"cargo deny took too long\n"
    found, kept = fetched / DATABASES, ready / DATABASES
    if not why and not (found.is_dir() and any(found.iterdir())):
        why = b"cargo deny left no database\n"
    if why:
        (ready / UNADVISED).write_bytes(why)
        return
    (ready / ADVISED).unlink(missing_ok=True)
    shutil.rmtree(kept, ignore_errors=True)
    found.rename(kept)
    (ready / UNADVISED).unlink(missing_ok=True)
    (ready / ADVISED).touch()


def main(argv=None):
    parser = argparse.ArgumentParser()
    parser.add_argument("step", choices=("fetch", "warm", "check"))
    for option in ("--job", "--cache", "--warm", "--home", "--box", "--mark", "--short", "--known"):
        parser.add_argument(option, type=Path, required=True)
    for option in ("--jobs", "--parent"):
        parser.add_argument(option, type=int, required=True)
    args = parser.parse_args(argv)
    try:
        if os.geteuid() == 0 or pwd.getpwuid(os.geteuid()).pw_name == "notchling-agent":
            raise Refused("runner_error")
        signal.signal(signal.SIGTERM, runner.on_stop)
        follow(args.parent)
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
    runner.GIT = own_git()
    sys.exit(main())
