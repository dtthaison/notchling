import ctypes
import functools
import os
import socket
import sys
import threading
import time

SOCKET_INFO = 3
ROOM = 2048
FAMILY_AT = 184
OPTIONS_AT = 188
STATE_AT = 192
PATH_AT = 282
PATH_ROOM = 104
LISTENS = 0x0002
DRAINING = 0x4000
NUMBERS = range(3, 1024)
MOST_CHILDREN = 1024
LOOKERS = 2
SECONDS = 40


@functools.lru_cache(maxsize=None)
def libproc():
    lib = ctypes.CDLL("/usr/lib/libproc.dylib")
    lib.proc_pidfdinfo.argtypes = [ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_void_p, ctypes.c_int]
    lib.proc_listchildpids.argtypes = [ctypes.c_int, ctypes.c_void_p, ctypes.c_int]
    return lib


def info(pid, number):
    room = ctypes.create_string_buffer(ROOM)
    return room.raw if libproc().proc_pidfdinfo(pid, number, SOCKET_INFO, room, ROOM) > 0 else None


def word(found, at):
    return int.from_bytes(found[at : at + 2], sys.byteorder)


def has(pid, number, at, flag):
    found = info(pid, number)
    return bool(found and word(found, at) & flag)


def is_draining(pid, number):
    return has(pid, number, STATE_AT, DRAINING)


def path_of(found):
    return os.fsdecode(found[PATH_AT : PATH_AT + PATH_ROOM].split(b"\0", 1)[0])


def listener(pid, path):
    want = os.path.realpath(path)
    for number in NUMBERS:
        found = info(pid, number)
        if not found or not word(found, OPTIONS_AT) & LISTENS:
            continue
        if word(found, FAMILY_AT) == socket.AF_UNIX and os.path.realpath(path_of(found)) == want:
            return number
    return None


def child_room():
    return (ctypes.c_int * MOST_CHILDREN)()


def children(pid, room=None):
    room = child_room() if room is None else room
    found = libproc().proc_listchildpids(pid, room, ctypes.sizeof(room))
    return [child for child in room[: max(0, min(found, MOST_CHILDREN))] if child > 0]


def look(pid, number, stop):
    pids, room = child_room(), ctypes.create_string_buffer(ROOM)
    pidfdinfo = libproc().proc_pidfdinfo
    while not stop.is_set():
        for child in children(pid, pids):
            pidfdinfo(child, number, SOCKET_INFO, room, ROOM)


def bring_about(pid, number, start_a_program, seconds=SECONDS):
    stop = threading.Event()
    lookers = [threading.Thread(target=look, args=(pid, number, stop), daemon=True) for _ in range(LOOKERS)]
    for looker in lookers:
        looker.start()
    end = time.monotonic() + seconds
    try:
        while not is_draining(pid, number) and time.monotonic() < end:
            start_a_program()
    finally:
        stop.set()
        for looker in lookers:
            looker.join()
    return is_draining(pid, number)
