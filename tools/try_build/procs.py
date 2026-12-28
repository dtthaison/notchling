import collections
import json
import os
import re
import signal
import subprocess
import sys
import threading
import time

Row = collections.namedtuple("Row", "parent group started command")

COLUMNS = ("pid=", "ppid=", "pgid=", "lstart=", "command=")
LINE = re.compile(r"^\s*(\d+)\s+(\d+)\s+(\d+)\s+(\S+\s+\S+\s+\d+\s+[\d:]+\s+\d+)\s(.*)$")
SOCKETS = re.compile(r"/tmp/cc-daemon-\d+/[0-9a-f]{8}\b")


def start_of(pid, shown):
    try:
        with open("/proc/%d/stat" % pid) as stat:
            return stat.read().rsplit(")", 1)[1].split()[19]
    except (OSError, IndexError):
        return shown


def table():
    args = ["/bin/ps", "-axwwE" if sys.platform == "darwin" else "axeww"]
    for column in COLUMNS:
        args += ["-o", column]
    for _ in range(3):
        done = subprocess.run(
            args,
            capture_output=True,
            timeout=20,
            stdin=subprocess.DEVNULL,
            env={"LC_ALL": "C", "TZ": "UTC"},
            start_new_session=True,
        )
        rows = {}
        for line in done.stdout.decode("utf-8", "replace").splitlines():
            found = LINE.match(line)
            if found:
                pid, started = int(found[1]), " ".join(found[4].split())
                if sys.platform != "darwin":
                    started = start_of(pid, started)
                rows[pid] = Row(int(found[2]), int(found[3]), started, found[5].strip())
        if os.getpid() in rows:
            return rows
    raise OSError("ps does not list the running programs: %s" % done.stderr.decode("utf-8", "replace").strip()[-200:])


def marked(home):
    return re.compile(r"(?:^|\s)HOME=" + re.escape(home) + r"(?:/|\s|$)")


def ours(rows, home, kept):
    mark = marked(home)
    mine = {pid for pid, row in rows.items() if mark.search(row.command)}
    mine |= {pid for pid, started in kept.items() if pid in rows and rows[pid].started == started}
    grown = True
    while grown:
        more = {pid for pid, row in rows.items() if row.parent in mine and pid not in mine}
        grown = bool(more)
        mine |= more
    return mine - {os.getpid(), os.getppid(), 0, 1}


def ended(row):
    return row.command.startswith("(") or "<defunct>" in row.command


class Keeper:
    def __init__(self, home, note=None, read=table, kill=os.kill, killpg=os.killpg):
        self.home = home
        self.note = note
        self.read = read
        self.kill = kill
        self.killpg = killpg
        self.lock = threading.Lock()
        self.kept = {}
        self.led = {}
        self.sockets = set()
        self.noted = None

    def add(self, child):
        with self.lock:
            row = self.read().get(child.pid)
            if row:
                self.kept[child.pid] = row.started
                if row.group == child.pid:
                    self.led[child.pid] = row.started
            self.write()
        return child

    def look(self):
        with self.lock:
            rows = self.read()
            mine = ours(rows, self.home, self.kept)
            self.kept = {pid: rows[pid].started for pid in mine}
            self.led = {pid: started for pid, started in self.led.items() if self.kept.get(pid) == started}
            mark = marked(self.home)
            for pid in mine:
                if mark.search(rows[pid].command):
                    self.sockets.update(SOCKETS.findall(rows[pid].command))
            self.write()
            return {pid: rows[pid] for pid in mine if not ended(rows[pid])}

    def write(self):
        now = {"processes": dict(self.kept), "sockets": sorted(self.sockets)}
        if self.note and now != self.noted:
            with open(self.note + ".new", "w") as out:
                json.dump(now, out)
            os.replace(self.note + ".new", self.note)
            self.noted = now

    def signal(self, pids, number):
        rows = self.look()
        sent = sorted(rows if pids is None else set(rows) & set(pids))
        for pid in sent:
            whole = rows[pid].group == pid and self.led.get(pid) == rows[pid].started
            try:
                (self.killpg if whole else self.kill)(pid, number)
            except (ProcessLookupError, PermissionError):
                pass
        return sent

    def stop(self, pids=None, patience=0.8):
        for number, wait in ((signal.SIGTERM, patience), (signal.SIGKILL, 1.0), (signal.SIGKILL, 3.0)):
            if not self.signal(pids, number):
                return []
            end = time.time() + wait
            while time.time() < end and self.left(pids):
                time.sleep(0.2)
        return self.left(pids)

    def left(self, pids=None):
        alive = self.look()
        return sorted(alive if pids is None else set(alive) & set(pids))
