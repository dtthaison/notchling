import datetime
import json
import os
import sqlite3
import sys
import threading
import time
import uuid

VERSION = "1.1.13"
HOME = os.environ["HOME"]
ROOT = os.path.join(HOME, ".gemini", "antigravity-cli")
TABLE = """CREATE TABLE IF NOT EXISTS conversation_summaries (conversation_id TEXT PRIMARY KEY, title TEXT,
    preview TEXT, step_count INTEGER, workspace_uris TEXT, status TEXT, last_modified_time TEXT,
    nesting_depth INTEGER, parent_conversation_id TEXT)"""
MODELS = {"availableModels": [{"modelId": "fake-a", "name": "Fake A"}], "currentModelId": "fake-a"}
writing = threading.Lock()
folders = {}


def write(message):
    with writing:
        print(json.dumps(dict({"jsonrpc": "2.0"}, **message)), flush=True)


def update(session, kind, **more):
    write({"method": "session/update", "params": {"sessionId": session, "update": dict({"sessionUpdate": kind}, **more)}})


def remember(session, text):
    os.makedirs(ROOT, exist_ok=True)
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M:%S")
    with sqlite3.connect(os.path.join(ROOT, "conversation_summaries.db")) as db:
        db.execute(TABLE)
        row = (session, text[:80], text[:80], 2, json.dumps(["file://" + folders.get(session, "/")]), "IDLE", stamp, 0, None)
        db.execute("INSERT OR REPLACE INTO conversation_summaries VALUES (?,?,?,?,?,?,?,?,?)", row)


def prompt(number, params):
    session = params["sessionId"]
    text = "".join(part.get("text") or "" for part in params.get("prompt") or [])
    update(session, "user_message_chunk", content={"type": "text", "text": text})
    while "SLOWTURN" in text and not os.path.exists(os.path.join(HOME, "let-go")):
        time.sleep(0.1)
    update(session, "agent_message_chunk", content={"type": "text", "text": "Fake answer."})
    remember(session, text)
    write({"id": number, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 10, "outputTokens": 3, "totalTokens": 13}}})


def answer(message):
    number, method, params = message.get("id"), message.get("method"), message.get("params") or {}
    if method == "initialize":
        can = {"loadSession": True, "promptCapabilities": {"image": True}, "sessionCapabilities": {"load": {}, "list": {}}}
        write({"id": number, "result": {"protocolVersion": 1, "agentCapabilities": can, "agentInfo": {"name": "stand-in", "version": VERSION}}})
    elif method in ("session/new", "session/load"):
        session = params.get("sessionId") or str(uuid.uuid4())
        folders[session] = params.get("cwd") or "/"
        write({"id": number, "result": {"sessionId": session, "models": MODELS, "configOptions": []}})
    elif method == "session/prompt":
        threading.Thread(target=prompt, args=(number, params), daemon=True).start()
    elif number is not None and method:
        write({"id": number, "result": {}})


def main(args):
    if args[:1] == ["--version"]:
        print(VERSION)
    elif args[:1] == ["acp"]:
        for line in sys.stdin:
            if line.strip():
                answer(json.loads(line))
    else:
        sys.exit("the stand-in for Antigravity doesn't know: " + " ".join(args[:2]))


main(sys.argv[1:])
