import json
import os
import shutil
import signal
import subprocess
import tempfile
import threading
import unittest
import urllib.request
from unittest import mock

import model
import procs
import tools
import world

HOME = "/tmp/nltry-a/01"


def row(parent, command, started="Mon Dec 28 08:00:00 2026"):
    return (parent, started, command)


class Ours(unittest.TestCase):
    def test_only_what_the_run_started_is_ours(self):
        rows = {
            10: row(1, "claude daemon run HOME=%s PATH=/bin" % HOME),
            11: row(10, "a child without a readable environment"),
            12: row(1, "claude HOME=%s1 PATH=/bin" % HOME),
            13: row(1, "kept from before"),
            14: row(1, "the number was given to another program", "Mon Dec 28 09:00:00 2026"),
            15: row(1, "started here"),
        }
        kept = {13: rows[13][1], 14: rows[13][1]}
        self.assertEqual(procs.ours(rows, HOME, {15, 99}, kept), {10, 11, 13, 15})

    def test_the_command_itself_is_never_ours(self):
        rows = {os.getpid(): row(1, "python HOME=%s" % HOME), 1: row(0, "launchd HOME=%s" % HOME)}
        self.assertEqual(procs.ours(rows, HOME, set(), {}), set())


class Stopping(unittest.TestCase):
    def keeper(self, deaf):
        rows = {10: row(1, "x HOME=" + HOME), 20: row(1, "x HOME=/Users/me")}
        sent = []

        def kill(pid, number):
            sent.append((pid, number))
            if number == signal.SIGKILL or not deaf:
                rows.pop(pid)

        return procs.Keeper(HOME, lambda: dict(rows), kill), sent

    def test_a_program_that_ends_is_asked_once(self):
        keeper, sent = self.keeper(False)
        self.assertEqual(keeper.stop(patience=0.01), [])
        self.assertEqual(sent, [(10, signal.SIGTERM)])

    def test_a_deaf_program_is_killed_and_others_are_left_alone(self):
        keeper, sent = self.keeper(True)
        self.assertEqual(keeper.stop(patience=0.01), [])
        self.assertEqual(sent, [(10, signal.SIGTERM), (10, signal.SIGKILL)])


class Folder(unittest.TestCase):
    def setUp(self):
        folder = os.path.realpath(tempfile.mkdtemp(dir="/tmp"))
        self.addCleanup(shutil.rmtree, folder, True)
        with mock.patch.object(world, "real_home", return_value="/Users/nobody-here"):
            self.at = world.World(folder, "/bin/false")
        self.addCleanup(self.at.close)


class Worlds(Folder):
    def test_nothing_of_the_callers_environment_goes_in(self):
        theirs = {"ANTHROPIC_API_KEY": "x", "NOTCHLING_DATA_ROOT": "/x", "CODEX_HOME": "/x"}
        with mock.patch.dict(os.environ, theirs):
            env = self.at.env()
        self.assertFalse(set(theirs) & set(env))
        self.assertEqual(env["HOME"], self.at.root)

    def test_login_programs_do_nothing(self):
        for name in ("security", "ssh", "gh", "osascript"):
            code, said = self.at.run([self.at.path("bin", name)], 5)
            self.assertEqual((code, said), (world.BLOCKED[name], ""))
        self.assertTrue(self.at.env()["PATH"].startswith(self.at.path("bin") + ":"))

    def test_a_folder_in_the_real_home_is_refused(self):
        with mock.patch.object(world, "real_home", return_value=os.path.dirname(self.at.root)):
            with self.assertRaisesRegex(world.Failed, "real home"):
                world.World(self.at.root, "/bin/false")

    def test_a_wait_ends_when_the_run_is_stopped(self):
        self.at.cancel.set()
        with self.assertRaises(world.Stopped):
            self.at.wait("nothing", lambda: False, 5)

    def test_a_wait_says_what_did_not_happen(self):
        with self.assertRaisesRegex(world.Failed, "the answer did not happen"):
            self.at.wait("the answer", lambda: False, 0, 0.01)


class StandIns(Folder):
    def test_codex_writes_a_rollout_and_can_go_on_with_it(self):
        tools.codex(self.at)
        codex = self.at.path(".local/bin/codex")
        code, said = self.at.run([codex, "exec", "--json", "-c", "a=1", "-C", self.at.work, "first"], 10)
        events = [json.loads(line) for line in said.splitlines()]
        kinds = [event["type"] for event in events]
        self.assertEqual((code, kinds), (0, ["thread.started", "turn.started", "item.completed", "turn.completed"]))
        again = [codex, "exec", "resume", "--json", events[0]["thread_id"], "second"]
        self.assertEqual(self.at.run(again, 10)[0], 0)
        self.assertNotEqual(self.at.run([codex, "login"], 10)[0], 0)
        tree = os.walk(self.at.path("codex/sessions"))
        found = [os.path.join(top, name) for top, _, names in tree for name in names]
        self.assertEqual(len(found), 1)
        with open(found[0]) as lines:
            written = [json.loads(line)["payload"].get("type") for line in lines]
        self.assertEqual((written.count("task_started"), written.count("task_complete")), (2, 2))

    def test_antigravity_answers_over_its_protocol_and_lists_the_session_after(self):
        tools.agy(self.at)
        agy = [self.at.path(".local/bin/agy"), "acp"]
        child = subprocess.Popen(agy, env=self.at.env(), stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        self.at.keeper.add(child)

        def ask(number, method, **params):
            child.stdin.write(json.dumps({"id": number, "method": method, "params": params}) + "\n")
            child.stdin.flush()
            while True:
                message = json.loads(child.stdout.readline())
                if message.get("id") == number:
                    return message["result"]

        ask(1, "initialize")
        session = ask(2, "session/new", cwd=self.at.work)["sessionId"]
        listed = self.at.path("gemini/antigravity-cli/conversation_summaries.db")
        self.assertFalse(os.path.exists(listed))
        said = ask(3, "session/prompt", sessionId=session, prompt=[{"type": "text", "text": "hi"}])
        self.assertEqual(said["stopReason"], "end_turn")
        self.assertTrue(os.path.exists(listed))
        child.stdin.close()
        child.wait(timeout=5)
        child.stdout.close()


class Models(unittest.TestCase):
    def setUp(self):
        self.model = model.Model()
        self.addCleanup(self.model.close)

    def ask(self, text):
        body = {"model": "fake-a", "stream": True, "messages": [{"role": "user", "content": text}]}
        request = urllib.request.Request(self.model.url + "/v1/messages", json.dumps(body).encode())
        with urllib.request.urlopen(request, timeout=10) as answer:
            events = [json.loads(line[6:]) for line in answer.read().decode().splitlines() if line.startswith("data: ")]
        return "".join(event.get("delta", {}).get("text", "") for event in events)

    def test_it_answers_and_remembers(self):
        self.assertEqual(self.ask("hello"), model.ANSWER)
        self.assertTrue(self.model.saw("hello"))

    def test_a_slow_turn_waits_until_it_is_let_go(self):
        got = []
        asking = threading.Thread(target=lambda: got.append(self.ask("SLOWTURN")))
        asking.start()
        for _ in range(200):
            if self.model.holding:
                break
            asking.join(0.01)
        self.assertEqual((self.model.holding, got), (1, []))
        self.model.release()
        asking.join(5)
        self.assertEqual(got, [model.ANSWER])

    def test_the_question_for_a_state_gets_a_state(self):
        told = json.loads(model.answer_to("Current state: x\nAssistant message tail: y"))
        self.assertEqual(told["state"], "done")
