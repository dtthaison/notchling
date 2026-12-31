import datetime
import fcntl
import json
import os
import sys
import time
import uuid

VERSION = "0.166.0"
VALUED = ("-c", "-m", "-C", "-s", "-i", "-p", "-o")
HOME = os.environ["HOME"]
CODEX = os.environ.get("CODEX_HOME") or os.path.join(HOME, ".codex")


def now():
    return datetime.datetime.now(datetime.timezone.utc)


def parse(args):
    options, words = {}, []
    left = list(args)
    while left:
        arg = left.pop(0)
        if arg == "--":
            words += left
            break
        if arg in VALUED:
            options[arg] = left.pop(0)
        elif not arg.startswith("-"):
            words.append(arg)
    return options, words


def find(session):
    for folder, _, names in os.walk(os.path.join(CODEX, "sessions")):
        for name in names:
            if name.endswith(session + ".jsonl"):
                return os.path.join(folder, name)
    sys.exit("Error: no rollout found for thread id " + session)


def begin(session):
    started = now().astimezone()
    folder = os.path.join(CODEX, "sessions", started.strftime("%Y/%m/%d"))
    os.makedirs(folder, exist_ok=True)
    return os.path.join(folder, "rollout-%s-%s.jsonl" % (started.strftime("%Y-%m-%dT%H-%M-%S"), session))


def say(event):
    print(json.dumps(event), flush=True)


def write_listed(folder):
    listed = os.path.join(HOME, "codex-writes.json")
    if not os.path.exists(listed):
        return
    with open(listed) as files:
        for name, text in json.load(files).items():
            with open(os.path.join(folder, name), "w") as out:
                out.write(text)


def turn(options, words):
    resumed = words[0] == "resume"
    if resumed:
        words = words[1:]
    session = words[0] if resumed else str(uuid.uuid4())
    text = words[-1]
    folder = options.get("-C") or os.getcwd()
    path = find(session) if resumed else begin(session)
    locks = os.path.join(CODEX, "thread-writer-locks")
    os.makedirs(locks, exist_ok=True)
    lock = open(os.path.join(locks, session + ".lock"), "w")
    fcntl.flock(lock, fcntl.LOCK_EX)
    number = str(uuid.uuid4())
    with open(path, "a") as rollout:

        def write(kind, payload):
            stamp = now().strftime("%Y-%m-%dT%H:%M:%S.") + "%03dZ" % (now().microsecond // 1000)
            rollout.write(json.dumps({"timestamp": stamp, "type": kind, "payload": payload}) + "\n")
            rollout.flush()

        if not resumed:
            write("session_meta", {"session_id": session, "id": session, "cwd": folder, "originator": "codex_exec", "cli_version": VERSION, "source": "exec"})
        say({"type": "thread.started", "thread_id": session})
        write("event_msg", {"type": "task_started", "turn_id": number})
        write("turn_context", {"turn_id": number, "cwd": folder, "approval_policy": "never", "model": options.get("-m") or "gpt-5.1"})
        write("event_msg", {"type": "user_message", "message": text})
        say({"type": "turn.started"})
        held = os.path.exists(os.path.join(HOME, "hold-codex"))
        if held:
            open(os.path.join(HOME, "codex-holding"), "w").close()
        while (held or "SLOWTURN" in text) and not os.path.exists(os.path.join(HOME, "let-go")):
            time.sleep(0.1)
        write_listed(folder)
        write("event_msg", {"type": "agent_message", "message": "Fake answer."})
        say({"type": "item.completed", "item": {"id": "item_0", "type": "agent_message", "text": "Fake answer."}})
        write("event_msg", {"type": "task_complete", "turn_id": number, "last_agent_message": "Fake answer."})
        say({"type": "turn.completed", "usage": {"input_tokens": 10, "cached_input_tokens": 0, "output_tokens": 3}})


def main(args):
    if args[:1] == ["--version"]:
        print("codex-cli " + VERSION)
    elif args[:1] == ["exec"]:
        turn(*parse(args[1:]))
    else:
        sys.exit("error: the stand-in for Codex doesn't know: " + " ".join(args[:2]))


main(sys.argv[1:])
