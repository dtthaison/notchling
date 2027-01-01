import functools
import os
import tempfile
import unittest

import procs


def short_folder():
    try:
        return os.path.realpath(tempfile.mkdtemp(dir="/tmp"))
    except PermissionError:
        return os.path.realpath(tempfile.mkdtemp())


@functools.cache
def programs_are_listed():
    try:
        return bool(procs.table())
    except PermissionError:
        return False


def need_the_programs():
    if not programs_are_listed():
        raise unittest.SkipTest("the running programs can't be listed here")
