import os
import shutil
import socket
import subprocess
import sys
import time
import unittest

import draining
from .places import short_folder


@unittest.skipUnless(sys.platform == "darwin", "libproc is macOS only")
class Listener(unittest.TestCase):
    def setUp(self):
        folder = short_folder()
        self.addCleanup(shutil.rmtree, folder, True)
        self.path = os.path.join(folder, "a.sock")
        lower = [self.made() for _ in range(4)]
        self.server = self.made()
        self.server.bind(self.path)
        self.server.listen()
        for spare in lower:
            spare.close()

    def made(self):
        found = socket.socket(socket.AF_UNIX)
        self.addCleanup(found.close)
        return found

    def test_the_listener_is_found_by_its_path_and_its_flags_read(self):
        client = self.made()
        client.connect(self.path)
        accepted, _ = self.server.accept()
        self.addCleanup(accepted.close)
        self.assertLess(accepted.fileno(), self.server.fileno())
        number = draining.listener(os.getpid(), self.path)
        self.assertEqual(number, self.server.fileno())
        self.assertFalse(draining.is_draining(os.getpid(), number))
        self.assertFalse(draining.has(os.getpid(), accepted.fileno(), draining.OPTIONS_AT, draining.LISTENS))
        self.assertIsNone(draining.listener(os.getpid(), self.path + "x"))

    def test_the_same_socket_is_read_in_a_child(self):
        number = self.server.fileno()
        child = subprocess.Popen(["/bin/cat"], stdin=subprocess.PIPE, pass_fds=(number,))
        self.addCleanup(child.communicate, timeout=60)
        self.assertIn(child.pid, draining.children(os.getpid()))
        self.assertTrue(draining.has(child.pid, number, draining.OPTIONS_AT, draining.LISTENS))

    def test_a_fault_that_does_not_come_is_not_claimed(self):
        number = self.server.fileno()
        self.assertFalse(draining.bring_about(os.getpid(), number, lambda: time.sleep(0.01), seconds=0.2))
