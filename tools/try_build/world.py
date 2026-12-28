import ctypes
import json
import os
import pwd
import shutil
import signal
import subprocess
import sys
import threading
import time

import api
import model
import procs

HERE = os.path.dirname(os.path.abspath(__file__))
PATH = "/usr/bin:/bin:/usr/sbin:/sbin"
BLOCKED = {"security": 44, "ssh": 255, "gh": 4, "osascript": 1, "open": 1}
LONGEST_SOCKET = 100


class Failed(Exception):
    pass


class Skipped(Exception):
    pass


class Stopped(Exception):
    pass


def real_home():
    return os.path.realpath(pwd.getpwuid(os.getuid()).pw_dir)


def inside(path, folder):
    path, folder = os.path.realpath(path).lower(), os.path.realpath(folder).lower()
    return path == folder or path.startswith(folder.rstrip("/") + "/")


def refuse_real(path, home=None):
    home = home or real_home()
    if inside(path, home) or inside(home, path):
        raise Failed("%s lies in the real home %s; nothing was started" % (path, home))
    return path


def own_program():
    if sys.platform == "darwin":
        size = 4096
        name = ctypes.create_string_buffer(size)
        libproc = ctypes.CDLL("/usr/lib/libproc.dylib")
        if libproc.proc_pidpath(os.getpid(), name, size) > 0:
            return os.path.realpath(name.value.decode())
    return os.path.realpath("/proc/self/exe" if os.path.exists("/proc/self/exe") else sys.executable)


def write_json(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as out:
        json.dump(value, out)


def script(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as out:
        out.write(text)
    os.chmod(path, 0o755)


def lines_in(path):
    try:
        with open(path) as lines:
            return len(lines.readlines())
    except OSError:
        return 0


class World:
    def __init__(self, folder, program, seconds=100, cancel=None):
        self.root = os.path.realpath(refuse_real(folder))
        self.program = program
        self.cancel = cancel or threading.Event()
        self.end = time.time() + seconds
        self.keeper = procs.Keeper(self.root, self.root + ".json")
        self.fake = None
        self.daemon = None
        self.link = None
        self.log_number = 0
        self.work = self.path("work")
        self.data = self.path("notchling")
        self.socket = os.path.join(self.data, "notchlingd.sock")
        if len(self.socket) > LONGEST_SOCKET:
            raise Failed("the folder's name is too long for a socket: %s" % self.socket)
        for name in ("claude", "codex", "gemini", "notchling", "work", "tmp", "log", "bin", ".local/bin"):
            os.makedirs(self.path(name), exist_ok=True)
        for name in ("claude", "codex", "gemini"):
            os.symlink(self.path(name), self.path("." + name))
        for name, code in BLOCKED.items():
            script(self.path("bin", name), "#!/bin/sh\nexit %d\n" % code)

    def path(self, *parts):
        return os.path.join(self.root, *parts)

    def env(self, **more):
        env = {
            "PATH": "%s:%s:%s" % (self.path("bin"), self.path(".local/bin"), PATH),
            "HOME": self.root,
            "CFFIXED_USER_HOME": self.root,
            "ZDOTDIR": self.root,
            "TMPDIR": self.path("tmp") + "/",
            "CLAUDE_CODE_TMPDIR": self.path("tmp"),
            "TERM": "xterm-256color",
            "LANG": "en_US.UTF-8",
            "USER": pwd.getpwuid(os.getuid()).pw_name,
            "SHELL": "/bin/sh",
            "DISABLE_AUTOUPDATER": "1",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1",
        }
        env.update(more)
        return env

    def model(self):
        if self.fake is None:
            self.fake = model.Model()
        return self.fake

    def pause(self, seconds):
        self.alive()
        self.cancel.wait(max(0.0, min(seconds, self.end - time.time())))
        self.alive()

    def alive(self):
        if self.cancel.is_set():
            raise Stopped("stopped")
        if time.time() > self.end:
            raise Failed("the case ran out of its time")

    def wait(self, what, probe, seconds=30, every=0.25):
        end = time.time() + seconds
        while True:
            found = probe()
            if found:
                return found
            if time.time() > end:
                raise Failed("%s did not happen within %d s" % (what, seconds))
            self.pause(every)

    def run(self, args, seconds=40, cwd=None, **env):
        self.alive()
        child = subprocess.Popen(
            args,
            cwd=cwd or self.work,
            env=self.env(**env),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            start_new_session=True,
        )
        self.keeper.add(child)
        try:
            out, _ = child.communicate(timeout=seconds)
        except subprocess.TimeoutExpired:
            child.kill()
            child.communicate()
            raise Failed("%s did not end within %d s" % (os.path.basename(args[0]), seconds))
        return child.returncode, out.decode("utf-8", "replace")

    def start(self, acting=True, **env):
        self.log_number += 1
        extra = {
            "NOTCHLING_DATA_ROOT": self.root,
            "NOTCHLING_DISK_WATCH": "off",
            "NOTCHLING_APP_TIER_PATHS": own_program(),
        }
        extra.update(env)
        with open(self.path("log", "daemon-%d.txt" % self.log_number), "wb") as log:
            self.daemon = subprocess.Popen(
                [self.program, "daemon"],
                cwd=self.root,
                env=self.env(**extra),
                stdin=subprocess.DEVNULL,
                stdout=log,
                stderr=log,
                start_new_session=True,
            )
        self.keeper.add(self.daemon)
        self.link = self.wait("the daemon's first answer", self.connected, 40, 0.1)
        if self.link.hello.get("tier") != "app":
            raise Failed("the daemon gives this command no app rights: %s" % self.link.hello)
        if acting:
            self.call("settings.set_acting", {"on": True})
        return self.link

    def connected(self):
        if self.daemon.poll() is not None:
            raise Failed("the daemon ended by itself with code %s: %s" % (self.daemon.returncode, self.daemon_said()))
        try:
            return self.connect()
        except (OSError, api.Gone):
            return None

    def connect(self, **more):
        return api.Api(self.socket, **more)

    def daemon_said(self, size=300):
        with open(self.path("log", "daemon-%d.txt" % self.log_number), errors="replace") as log:
            return log.read()[-size:].strip()

    def call(self, op, args=None):
        self.alive()
        return self.link.call(op, args)

    def halt(self, crash=False):
        if self.link:
            self.link.close()
            self.link = None
        if self.daemon is None:
            return
        self.daemon.send_signal(signal.SIGKILL if crash else signal.SIGTERM)
        try:
            self.daemon.wait(timeout=15)
        except subprocess.TimeoutExpired:
            self.daemon.kill()
            self.daemon.wait(timeout=5)
        self.daemon = None

    def restart(self, crash=False, **env):
        self.halt(crash)
        return self.start(**env)

    def rows(self, **args):
        return self.call("sessions.list", args or None)

    def row(self, needle, **args):
        return next((row for row in self.rows(**args) if needle in row["id"]), None)

    def outbox(self, session=None):
        return self.call("outbox.list", {"session": session} if session else None)

    def send(self, session, text, **more):
        return self.call("session.send", dict({"id": session, "text": text}, **more))

    def check(self, true, why):
        if not true:
            raise Failed(why)

    def close(self):
        if self.link:
            self.link.close()
            self.link = None
        left = self.keeper.stop()
        if self.fake:
            self.fake.close()
        for folder in self.keeper.sockets:
            shutil.rmtree(folder, ignore_errors=True)
        return left
