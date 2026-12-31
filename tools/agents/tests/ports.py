import unittest


def serving(server, handler):
    try:
        return server(("127.0.0.1", 0), handler)
    except PermissionError:
        raise unittest.SkipTest("no port can be opened here") from None
