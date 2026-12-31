#!/usr/bin/env python3
import argparse
import ctypes
import hashlib
import json
import os
import pwd
import re
import secrets
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_runner as runner  # noqa: E402
from check_runner import Check, Deadline, Refused, Stopped, git_args  # noqa: E402

XCODE_LINK = "/var/db/xcode_select_link"
PREFIXES = ("/opt/homebrew", "/usr/local")
PROGRAMS = ("bin", "Cellar", "opt", "lib")
DENY_TOOL = "cargo-deny"
TOOLCHAIN = "Toolchains/XcodeDefault.xctoolchain/usr/bin"
ROOM_PARTS = ("repo", "target", "home", "tmp", "cargo", "note")
STAGE_S = 600
WARM_S = 3600
MOST_NAMED = 400
MOST_NAMED_BYTES = 24_000
NOFOLLOW = 1
NAME = re.compile(r"\w[\w:]*")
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

    def named(self):
        try:
            lines = runner.read_file(self.note, self.listed.name).decode("utf-8").splitlines()
        except (OSError, ValueError, Refused):
            return None
        groups = {}
        for target, _, name in (line.partition("\t") for line in lines):
            if not runner.TARGET.fullmatch(target) or not NAME.fullmatch(name):
                return None
            groups.setdefault(target, {})[name] = None
        named = [name for names in groups.values() for name in names]
        if not 0 < len(named) <= MOST_NAMED or sum(len(n.encode()) for n in named) > MOST_NAMED_BYTES:
            return None
        return {target: list(names) for target, names in groups.items()}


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
        self.raw = process
        self.process = self.git_box
        self.deadline = time.monotonic() + STAGE_S
        self.count = 0
        self.at = None
        self.facts = {}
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
                raise Refused("runner_error", done.output)

        if warm is not None:
            for part in ("repo", "target"):
                copy_tree(warm / part, room.folder / part)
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
            forget_old_place(room.target, json.loads((warm / "made.json").read_bytes())["at"])
        self.deadline = time.monotonic() + self.manifest["timeoutS"]
        return room

    def warmed(self):
        return self.warm if (self.warm / "made.json").is_file() else None

    def checkout(self, revision):
        self.at = self.room(revision, warm=self.warmed())
        return self.at

    def confined(self, argv, cwd=None):
        return self.inside(self.at, argv, cwd)

    def missing(self):
        if not self.manifest["lock"]["cargo"] or shutil.which(DENY_TOOL, path=self.env["PATH"]):
            return []
        return [DENY_TOOL]

    def run_check(self, kind, start):
        missing = self.missing()
        if missing:
            self.env["NOTCHLING_CHECK_DENY"] = "0"
        room = self.checkout(self.manifest["sha"])
        start = time.monotonic()
        mode = ["--changed", self.manifest["base"]] if kind == "docs" else ["--full"]
        outcome = self.inside(room, ["/bin/bash", str(self.script), *mode])
        output, clean, excused = outcome.output, outcome.code == 0, []
        if outcome.code == runner.ONLY_TESTS:
            try:
                clean, excused, note = self.excuse(room)
            except Deadline as late:
                late.output = output
                raise
            output = output[:runner.MAX_OUTPUT - len(note)] + note
        self.step(kind, "pass" if clean else "fail", output, start)
        facts = {"excused": excused if clean else [], "missing": missing}
        self.steps[-1].update({name: found for name, found in facts.items() if found})

    def excuse(self, room):
        wanted = room.named()
        if wanted is None:
            return False, [], b""
        base = self.room(self.manifest["base"], warm=self.warmed())
        both, all_fail = [], True
        for target, names in wanted.items():
            outcome = self.inside(base, ["cargo", "test", "--offline", "--locked", *target.split(), "--",
                                         "--exact", *names])
            failed = {line[5:-11].decode("utf-8", "replace") for line in outcome.output.splitlines()
                      if line.startswith(b"test ") and line.endswith(b" ... FAILED")}
            found = [name for name in names if name in failed] if outcome.code == 101 else []
            both.extend(found)
            all_fail &= len(found) == len(names)
        if not both:
            return False, [], b""
        note = (runner.ON_BASE + "\n".join(both) + "\n").encode()[:runner.MAX_EVIDENCE]
        if not all_fail:
            return False, both, note
        clean, said = self.rest_passes(room, wanted)
        return clean, both, (note + said)[:runner.MAX_EVIDENCE * 2]

    def rest_passes(self, room, wanted):
        self.deadline = time.monotonic() + self.manifest["timeoutS"]
        every = ["cargo", "test", "--offline", "--locked", "--workspace", "--no-fail-fast", "--"]
        names = sorted({name for names in wanted.values() for name in names})
        listed = self.inside(room, [*every, "--list", "--format", "terse"])
        known = listed.output.decode("utf-8", "replace").splitlines()
        for name in names:
            if known.count(f"{name}: test") > sum(name in found for found in wanted.values()):
                return False, f"\n{name} is the name of more than one test.\n".encode()
        rest = self.inside(room, [*every, "--exact", *(word for name in names for word in ("--skip", name))])
        if rest.code == 0 and listed.code == 0:
            return True, b""
        return False, b"\nThe other tests did not pass on their own:\n" + rest.output[-runner.MAX_EVIDENCE:]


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


def check_here(folder, options, process=runner.run_process):
    return with_out(folder, options, process, lambda here: here.execute())


def warm_here(folder, options, process=runner.run_process):
    return with_out(folder, options, process, make_warm)


def make_warm(here):
    here.prepare()
    if not here.manifest["lock"]["cargo"]:
        return {"warm": None, "made": False}
    if here.warmed():
        return {"warm": here.warm.name, "made": False}
    staging = here.options.warm / f".{secrets.token_hex(16)}"
    room = here.room(here.manifest["base"], folder=staging)
    here.deadline = time.monotonic() + WARM_S
    built = ["--offline", "--locked", "--workspace"]
    for command in (["cargo", "test", *built, "--no-run"], ["cargo", "clippy", *built, "--all-targets"]):
        done = here.inside(room, command)
        if done.code and command[1] == "test":
            raise Refused("base_unbuilt", runner.said(command, done))
    for part in ("home", "tmp", "cargo", "note"):
        shutil.rmtree(staging / part, ignore_errors=True)
    (staging / "made.json").write_text(json.dumps({"at": str(staging.resolve())}), encoding="utf-8")
    staging.rename(here.warm)
    return {"warm": here.warm.name, "made": True}


def fetch_here(folder, cache, home, process=runner.run_process):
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
        output = getattr(error, "output", None)
        if isinstance(output, bytes) and output:
            print(output[-4096:].decode("utf-8", "replace").rstrip(), file=sys.stderr)
        reason = "timeout" if isinstance(error, Deadline) else str(error) if isinstance(error, Refused) else ""
        print(reason or "runner_error", file=sys.stderr)
        return 3 if isinstance(error, Deadline) else 1
    return 0


if __name__ == "__main__":
    runner.GIT = runner.own_git()
    sys.exit(main())
