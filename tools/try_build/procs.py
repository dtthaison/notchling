import os
import re
import signal
import subprocess
import threading
import time

LINE = re.compile(r"^\s*(\d+)\s+(\d+)\s+(\S+\s+\S+\s+\d+\s+[\d:]+\s+\d+)\s(.*)$")
SOCKETS = re.compile(r"/tmp/cc-daemon-\d+/[0-9a-f]{8}(?=/)")


def table():
    args = ["/bin/ps", "-axwwE", "-o", "pid=,ppid=,lstart=,command="]
    done = subprocess.run(args, capture_output=True, timeout=20, stdin=subprocess.DEVNULL)
    rows = {}
    for line in done.stdout.decode("utf-8", "replace").splitlines():
        found = LINE.match(line)
        if found:
            rows[int(found[1])] = (int(found[2]), " ".join(found[3].split()), found[4].strip())
    return rows


def ours(rows, home, roots, kept):
    mark = re.compile(r"(?:^|\s)HOME=" + re.escape(home) + r"(?:/|\s|$)")
    mine = {pid for pid, (_, _, command) in rows.items() if mark.search(command)}
    mine |= {pid for pid in roots if pid in rows}
    mine |= {pid for pid, started in kept.items() if pid in rows and rows[pid][1] == started}
    grown = True
    while grown:
        more = {pid for pid, (parent, _, _) in rows.items() if parent in mine and pid not in mine}
        grown = bool(more)
        mine |= more
    return mine - {os.getpid(), os.getppid(), 0, 1}


class Keeper:
    def __init__(self, home, read=table, kill=os.kill):
        self.home = home
        self.read = read
        self.kill = kill
        self.lock = threading.Lock()
        self.roots = set()
        self.kept = {}
        self.sockets = set()

    def add(self, child):
        with self.lock:
            self.roots.add(child.pid)
        return child

    def look(self):
        rows = self.read()
        with self.lock:
            mine = ours(rows, self.home, self.roots, self.kept)
            self.kept = {pid: rows[pid][1] for pid in mine}
            for pid in mine:
                self.sockets.update(SOCKETS.findall(rows[pid][2]))
            return {pid: rows[pid] for pid in mine if not rows[pid][2].startswith(("(", "<defunct>"))}

    def signal(self, pids, number):
        for pid in pids:
            try:
                self.kill(pid, number)
            except (ProcessLookupError, PermissionError):
                pass

    def stop(self, pids=None, patience=0.8):
        for number, wait in ((signal.SIGTERM, patience), (signal.SIGKILL, 1.0), (signal.SIGKILL, 3.0)):
            left = self.left(pids)
            if not left:
                return []
            self.signal(left, number)
            end = time.time() + wait
            while time.time() < end and self.left(pids):
                time.sleep(0.2)
        return self.left(pids)

    def left(self, pids=None):
        alive = self.look()
        return sorted(alive if pids is None else set(alive) & set(pids))
