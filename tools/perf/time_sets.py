import json
import os
import signal
import subprocess
import sys
import time

CONFIG = ".notchling/checks.json"
WINDOWS = "windows"
TIMEOUT_STATUS = 142


def steps_of(sets, name, seen=()):
    spec = sets[name]
    parent = spec.get("extends")
    inherited = steps_of(sets, parent, seen + (name,)) if parent and parent not in seen else []
    return inherited + spec.get("steps", [])


def plan(config, kind):
    sets = config["sets"]
    if kind == "full":
        return steps_of(sets, "full")
    lane = steps_of(sets, "fast")
    for step in steps_of(sets, "full"):
        if step["id"] == WINDOWS:
            run = list(step["run"])
            if "--changed" not in run:
                run.append("--changed")
            lane.append({**step, "run": run})
    return lane


def signal_group(pid, sig):
    try:
        os.killpg(pid, sig)
    except (ProcessLookupError, PermissionError):
        pass


def run_step(run, limit):
    process = subprocess.Popen(run, stdout=sys.stderr, stderr=sys.stderr, start_new_session=True)
    try:
        return process.wait(timeout=limit)
    except subprocess.TimeoutExpired:
        signal_group(process.pid, signal.SIGTERM)
        try:
            process.wait(timeout=2)
        except subprocess.TimeoutExpired:
            pass
        signal_group(process.pid, signal.SIGKILL)
        process.wait()
        return TIMEOUT_STATUS


def main(argv):
    if len(argv) != 3 or argv[1] not in ("lane", "full"):
        print("usage: time_sets.py lane|full <limit seconds>", file=sys.stderr)
        return 2
    limit = int(argv[2])
    with open(CONFIG) as handle:
        config = json.load(handle)
    started = time.monotonic()
    status = 0
    for step in plan(config, argv[1]):
        left = limit - (time.monotonic() - started)
        if left <= 0:
            status = TIMEOUT_STATUS
            break
        own = step.get("timeoutSeconds")
        code = run_step(step["run"], min(left, own) if own else left)
        if code != 0:
            status = code
            break
    print(int(time.monotonic() - started), status)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
