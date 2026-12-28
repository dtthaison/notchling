import json
import socket


class Refused(Exception):
    def __init__(self, op, error):
        super().__init__("%s: %s" % (op, error.get("message") or error))
        self.op = op
        self.error = error
        self.reason = (error.get("data") or {}).get("reason")


class Gone(Exception):
    pass


class Api:
    def __init__(self, path, timeout=30, longest=16 << 20):
        self.socket = socket.socket(socket.AF_UNIX)
        self.socket.settimeout(timeout)
        try:
            self.socket.connect(path)
        except OSError:
            self.socket.close()
            raise
        self.lines = self.socket.makefile("rb")
        self.number = 0
        self.partial = False
        hello = {"client": "app", "version": "0.1.0", "api": 1}
        if longest:
            hello["maxLine"] = longest
        self.hello = self.call("hello", hello)

    def call(self, op, args=None):
        self.number += 1
        line = json.dumps({"id": self.number, "op": op, "args": args or {}}) + "\n"
        try:
            self.socket.sendall(line.encode())
            while True:
                answer = self.lines.readline()
                if not answer:
                    raise Gone("Notchling's daemon closed the connection during %s" % op)
                message = json.loads(answer)
                if message.get("id") == self.number:
                    break
        except socket.timeout:
            self.close()
            raise Gone("Notchling's daemon did not answer %s in time" % op)
        except OSError as error:
            raise Gone("Notchling's daemon went away during %s (%s)" % (op, error))
        if "err" in message:
            raise Refused(op, message["err"])
        self.partial = bool(message.get("partial"))
        return message.get("ok")

    def close(self):
        for part in (self.lines, self.socket):
            try:
                part.close()
            except OSError:
                pass
