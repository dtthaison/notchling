import glob
import json
import os
import shutil
import stat

import procs

PREFIX = "nltry-"
MARK = "try-build.json"


def claim(folder):
    with open(os.path.join(folder, MARK), "w") as out:
        json.dump({"pid": os.getpid(), "started": procs.table()[os.getpid()].started}, out)


def read(path):
    try:
        with open(path) as text:
            found = json.load(text)
    except (OSError, ValueError):
        return {}
    return found if isinstance(found, dict) else {}


def own(folder):
    try:
        found, mark = os.lstat(folder), os.lstat(os.path.join(folder, MARK))
    except OSError:
        return False
    private = stat.S_ISDIR(found.st_mode) and not found.st_mode & 0o077
    return private and stat.S_ISREG(mark.st_mode) and found.st_uid == mark.st_uid == os.getuid()


def abandoned(base, table):
    folders = [os.path.join(os.path.realpath(base), name) for name in sorted(os.listdir(base)) if name.startswith(PREFIX)]
    owners = [(folder, read(os.path.join(folder, MARK))) for folder in filter(own, folders)]
    rows = table() if owners else {}
    for folder, owner in owners:
        now = rows.get(owner.get("pid"))
        if owner.get("started") and not (now and now.started == owner["started"]):
            yield folder


def sweep(folder, keeper=None):
    keeper = keeper or procs.Keeper(folder)
    for path in glob.glob(os.path.join(glob.escape(folder), "[0-9][0-9].json")):
        note = read(path)
        keeper.kept.update({int(pid): started for pid, started in note.get("processes", {}).items()})
        keeper.sockets.update(name for name in note.get("sockets", []) if procs.SOCKETS.fullmatch(name))
    left = keeper.stop()
    if left:
        return left
    for sockets in keeper.sockets:
        shutil.rmtree(sockets, ignore_errors=True)
    shutil.rmtree(folder, ignore_errors=True)
    return []


def clear(base):
    return {folder: sweep(folder) for folder in abandoned(base, procs.table)}
