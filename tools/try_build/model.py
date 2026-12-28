import http.server
import json
import threading
import time

ANSWER = "Fake answer."
HELD = "SLOWTURN"
SUMMARY = "<summary>The fake summary of the earlier talk.</summary>"
STATE = {"state": "done", "tempo": "idle", "detail": ANSWER, "needs": None, "output": {"result": ANSWER}}


def words(content):
    if isinstance(content, str):
        return content
    if not isinstance(content, list):
        return ""
    parts = [part.get("text") or "" for part in content if isinstance(part, dict) and part.get("type") == "text"]
    return "\n".join(parts)


def last_said(body):
    messages = body.get("messages") or []
    for message in reversed(messages):
        if message.get("role") == "user":
            return words(message.get("content"))
    return ""


def wants_summary(text):
    return "summary of the conversation" in text.lower() or "summarize the" in text.lower()


def answer_to(text):
    if "Assistant message tail" in text and "Current state:" in text:
        return json.dumps(STATE)
    return SUMMARY if wants_summary(text) else ANSWER


class Model:
    def __init__(self):
        self.seen = []
        self.lock = threading.Lock()
        self.free = threading.Event()
        self.closed = threading.Event()
        self.holding = 0
        model = self

        class Handler(http.server.BaseHTTPRequestHandler):
            protocol_version = "HTTP/1.1"

            def log_message(self, *args):
                pass

            def do_HEAD(self):
                self.plain({})

            def do_GET(self):
                self.plain({"data": [{"id": "fake-a", "object": "model"}], "object": "list"})

            def do_POST(self):
                length = int(self.headers.get("Content-Length") or 0)
                try:
                    body = json.loads(self.rfile.read(length) or b"{}")
                except ValueError:
                    body = {}
                try:
                    model.answer(self, self.path, body)
                except OSError:
                    self.close_connection = True

            def plain(self, value, code=200):
                data = json.dumps(value).encode()
                self.send_response(code)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                if self.command != "HEAD":
                    self.wfile.write(data)

            def stream(self):
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Connection", "close")
                self.end_headers()
                self.close_connection = True

            def event(self, value, name=None):
                head = "event: %s\n" % name if name else ""
                data = value if isinstance(value, str) else json.dumps(value)
                self.wfile.write(("%sdata: %s\n\n" % (head, data)).encode())
                self.wfile.flush()

        class Server(http.server.ThreadingHTTPServer):
            daemon_threads = True

            def handle_error(self, request, address):
                pass

        self.server = Server(("127.0.0.1", 0), Handler)
        self.port = self.server.server_address[1]
        self.url = "http://127.0.0.1:%d" % self.port
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def hold(self):
        self.free.clear()

    def release(self):
        self.free.set()

    def saw(self, needle):
        with self.lock:
            return sum(1 for text in self.seen if needle in text)

    def wait_for_release(self, ping):
        with self.lock:
            self.holding += 1
        try:
            while not (self.free.is_set() or self.closed.is_set()):
                ping()
                self.free.wait(0.5)
        finally:
            with self.lock:
                self.holding -= 1

    def answer(self, http_call, path, body):
        if "count_tokens" in path:
            return http_call.plain({"input_tokens": 10})
        text = last_said(body)
        with self.lock:
            self.seen.append(text)
        say = answer_to(text)
        if "chat/completions" in path:
            return self.chat(http_call, body, text, say)
        return self.messages(http_call, body, text, say)

    def chat(self, http_call, body, text, say):
        http_call.stream()
        if HELD in text:
            http_call.event({"choices": [{"index": 0, "delta": {"content": "Working. "}}]})
            self.wait_for_release(lambda: http_call.event({"choices": []}))
        http_call.event({"choices": [{"index": 0, "delta": {"content": say}}]})
        http_call.event({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]})
        http_call.event({"choices": [], "usage": {"prompt_tokens": 10, "completion_tokens": 3}})
        http_call.event("[DONE]")

    def messages(self, http_call, body, text, say):
        head = {
            "id": "msg_%d" % time.time_ns(),
            "type": "message",
            "role": "assistant",
            "model": body.get("model"),
            "content": [],
            "stop_reason": None,
            "stop_sequence": None,
            "usage": {"input_tokens": 10, "output_tokens": 1},
        }
        if not body.get("stream"):
            whole = dict(head, content=[{"type": "text", "text": say}], stop_reason="end_turn")
            return http_call.plain(whole)
        http_call.stream()

        def event(name, **value):
            http_call.event(dict(value, type=name), name)

        event("message_start", message=head)
        if HELD in text:
            self.wait_for_release(lambda: event("ping"))
        event("content_block_start", index=0, content_block={"type": "text", "text": ""})
        event("content_block_delta", index=0, delta={"type": "text_delta", "text": say})
        event("content_block_stop", index=0)
        event("message_delta", delta={"stop_reason": "end_turn", "stop_sequence": None}, usage={"output_tokens": 5})
        event("message_stop")

    def close(self):
        self.closed.set()
        self.free.set()
        self.server.shutdown()
        self.server.server_close()
