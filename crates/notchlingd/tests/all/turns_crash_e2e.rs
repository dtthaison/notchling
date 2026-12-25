use crate::common;

use common::{home, scratch, Daemon, Dir};
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const SESSION: &str = "0a1b2c3d-1111-4222-8333-444455556666";
const LIVES: &str = "lives";
const GO: &str = "go";
const RESTARTED: &str = "Notchling restarted while you worked";
const STILL: &str = "Still working in a process from before Notchling restarted";
const LONGER_THAN_THE_SETTLE: Duration = Duration::from_secs(9);

#[derive(Clone, Copy)]
struct Tool {
    name: &'static str,
    prefix: &'static str,
    send: &'static str,
    script: &'static str,
}

const CODEX: Tool = Tool {
    name: "codex",
    prefix: "codex:",
    send: "codex.send",
    script: r#"#!/bin/sh
[ -n "$NL_PROBE" ] && exit 0
for last; do :; done
echo $$ > "@H/pid"
printf '%s\n' '{"type":"event_msg","payload":{"type":"task_started"}}' >> "@LOG"
printf '%s\n' '{"type":"thread.started","thread_id":"@ID"}' '{"type":"turn.started"}'
printf '%s\n' "$last" >> "@H/turns"
i=0
while [ ! -e "@H/go" ] && [ $i -lt 900 ]; do
  [ -e "@H/lives" ] || printf '%s\n' '{"type":"item.updated"}' || exit 1
  sleep 0.1
  i=$((i+1))
done
printf '%s\n' '{"type":"event_msg","payload":{"type":"task_complete"}}' >> "@LOG"
"#,
};

const AGY: Tool = Tool {
    name: "agy",
    prefix: "agy:",
    send: "agy.send",
    script: r#"#!/bin/sh
[ -n "$NL_PROBE" ] && exit 0
echo $$ > "@H/pid"
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"session/prompt"'*)
      printf '%s\n' '{"step_index":1,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","created_at":"2026-12-25T10:00:00Z","content":"<USER_REQUEST>\ngo\n</USER_REQUEST>"}' >> "@LOG"
      printf '%s\n' "$line" >> "@H/turns" ;;
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":1}}\n' "$id" ;;
    *'"session/load"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
  esac
done
[ -e "@H/lives" ] || exit 0
i=0
while [ ! -e "@H/go" ] && [ $i -lt 900 ]; do sleep 0.1; i=$((i+1)); done
printf '%s\n' '{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-25T10:01:00Z","content":"All done."}' >> "@LOG"
"#,
};

struct World {
    dir: Dir,
    root: PathBuf,
    home: PathBuf,
    tool: Tool,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::write(self.home.join(GO), "");
        if let Some(pid) = self.process().filter(|pid| alive(*pid)) {
            common::kill_tree(pid);
        }
    }
}

fn alive(pid: u32) -> bool {
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "gave up waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn app(root: &Path) -> Client {
    let mut client = common::connect(root, ClientKind::App);
    client.set_timeout(Duration::from_secs(30));
    client
        .call("settings.set_acting", json!({"on": true}))
        .unwrap();
    client
}

fn log_file(tool: Tool, root: &Path) -> PathBuf {
    match tool.name {
        "codex" => root.join(format!(
            "codex/sessions/2026/12/25/rollout-2026-12-25T10-00-00-{SESSION}.jsonl"
        )),
        _ => root.join(format!(
            "gemini/antigravity-cli/brain/{SESSION}/.system_generated/logs/transcript.jsonl"
        )),
    }
}

fn antigravity_list(root: &Path, work: &Path) {
    let file = root.join("gemini/antigravity-cli/conversation_summaries.db");
    let db = rusqlite::Connection::open(file).unwrap();
    db.execute_batch(
        "CREATE TABLE conversation_summaries (conversation_id TEXT, title TEXT, preview TEXT, \
         workspace_uris TEXT, status TEXT, last_modified_time TEXT, nesting_depth INTEGER);",
    )
    .unwrap();
    db.execute(
        "INSERT INTO conversation_summaries VALUES (?1, 'Fake', '', ?2, 'IDLE', \
         strftime('%Y-%m-%d %H:%M:%S.000000+00:00', 'now'), 0)",
        rusqlite::params![
            SESSION,
            json!([format!("file://{}", work.display())]).to_string()
        ],
    )
    .unwrap();
}

fn world(tool: Tool, tag: &str) -> World {
    let dir = scratch(tag);
    let root = dir.0.join("root");
    let home = home(&dir.0);
    let work = dir.0.join("work");
    std::fs::create_dir_all(root.join("notchling/daemon")).unwrap();
    std::fs::create_dir_all(root.join(".local/bin")).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    let log = log_file(tool, &root);
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    if tool.name == "codex" {
        let meta = json!({"type": "session_meta", "payload": {"id": SESSION, "cwd": work}});
        std::fs::write(&log, format!("{meta}\n")).unwrap();
    } else {
        antigravity_list(&root, &work);
    }
    let program = root.join(".local/bin").join(tool.name);
    let script = tool
        .script
        .replace("@H", &home.to_string_lossy())
        .replace("@LOG", &log.to_string_lossy())
        .replace("@ID", SESSION);
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    common::spawn_retrying(Command::new(&program).env("NL_PROBE", "1"))
        .wait()
        .unwrap();
    World {
        dir,
        root,
        home,
        tool,
    }
}

impl World {
    fn row(&self) -> String {
        format!("{}{SESSION}", self.tool.prefix)
    }

    fn turns(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.home.join("turns")).unwrap_or_default();
        text.lines().map(str::to_string).collect()
    }

    fn process(&self) -> Option<u32> {
        let text = std::fs::read_to_string(self.home.join("pid")).ok()?;
        text.trim().parse().ok()
    }

    fn say(&self, client: &mut Client, text: &str) {
        client
            .call(self.tool.send, json!({"id": self.row(), "text": text}))
            .unwrap();
    }

    fn listed(&self, client: &mut Client) -> Value {
        let rows = client
            .call("sessions.list", json!({"tools": "all"}))
            .unwrap();
        let rows = rows.as_array().cloned().unwrap_or_default();
        rows.into_iter()
            .find(|row| row["id"] == self.row())
            .unwrap_or_default()
    }

    fn shells_named(&self) -> Value {
        let status = ["update", "status", "--json"];
        let (code, out, err) = common::notchling(&self.root, &self.home, &status);
        assert_eq!(code, 0, "{err}");
        let said: Value = serde_json::from_str(&out).unwrap();
        said["running"]["shells"].clone()
    }

    fn shell_job(&self, client: &mut Client, key: &str, command: &str) -> String {
        let status = client.call("cluster.status", json!({})).unwrap();
        let job = json!({
            "node": status["me"], "tool": "shell", "cwd": self.dir.0.join("work"),
            "command": command, "key": key,
        });
        let mut id = String::new();
        until("the shell job to start", || {
            let started = client.call("cluster.dispatch", job.clone());
            started.is_ok_and(|reply| {
                id = reply["job"].as_str().unwrap_or_default().to_string();
                !id.is_empty()
            })
        });
        id
    }

    fn crashes_in_a_turn(&self) -> u32 {
        assert!(self.dir.0.is_dir());
        let mut daemon = Daemon::start_for_app(&self.root, &self.home);
        let mut client = app(&self.root);
        self.say(&mut client, "go");
        until("the turn to run", || self.turns().len() == 1);
        let saved = self.root.join("notchling/turns-running.json");
        until("the turn to be saved", || {
            std::fs::read_to_string(&saved).is_ok_and(|text| text.contains("\"pid\""))
        });
        let status = client.call("update.status", json!({})).unwrap();
        assert_eq!(status["running"]["pauses"], json!([self.row()]));
        daemon.crash();
        self.process().unwrap()
    }
}

fn a_turn_that_died_with_the_daemon_goes_on(tool: Tool, tag: &str) {
    let world = world(tool, tag);
    let process = world.crashes_in_a_turn();
    until("the tool to end with the daemon", || !alive(process));
    let _daemon = Daemon::start_for_app(&world.root, &world.home);
    let _client = app(&world.root);
    until("the session to go on", || world.turns().len() == 2);
    let turns = world.turns();
    assert!(turns[1].contains(RESTARTED), "{turns:?}");
    std::thread::sleep(LONGER_THAN_THE_SETTLE);
    assert_eq!(world.turns().len(), 2, "it is told once");
}

fn a_turn_that_lives_on_is_left_alone(tool: Tool, tag: &str) {
    let world = world(tool, tag);
    std::fs::write(world.home.join(LIVES), "").unwrap();
    let process = world.crashes_in_a_turn();
    let _daemon = Daemon::start_for_app(&world.root, &world.home);
    let mut client = app(&world.root);
    until("the row to say so", || {
        let row = world.listed(&mut client);
        row["label"] == "Working" && row["detail"] == STILL
    });
    world.say(&mut client, "and then this");
    std::thread::sleep(LONGER_THAN_THE_SETTLE);
    assert!(alive(process), "the daemon ended a turn it should leave");
    assert_eq!(world.turns().len(), 1, "a second turn beside the first");

    std::fs::write(world.home.join(GO), "").unwrap();
    until("the first turn to end", || !alive(process));
    until("the message that waited", || world.turns().len() == 2);
    let turns = world.turns();
    assert!(turns[1].contains("and then this"), "{turns:?}");
    until("the row to drop the note", || {
        world.listed(&mut client)["detail"] != STILL
    });
    assert_eq!(world.turns().len(), 2, "a finished turn isn't continued");
}

#[test]
fn a_codex_turn_that_died_with_the_daemon_goes_on() {
    a_turn_that_died_with_the_daemon_goes_on(CODEX, "tc-codex-dies");
}

#[test]
fn an_antigravity_turn_that_died_with_the_daemon_goes_on() {
    a_turn_that_died_with_the_daemon_goes_on(AGY, "tc-agy-dies");
}

#[test]
fn a_codex_turn_that_outlives_the_daemon_is_left_alone() {
    a_turn_that_lives_on_is_left_alone(CODEX, "tc-codex-lives");
}

#[test]
fn an_antigravity_turn_that_outlives_the_daemon_is_left_alone() {
    a_turn_that_lives_on_is_left_alone(AGY, "tc-agy-lives");
}

fn stop_ends_a_turn_that_lives_on(tool: Tool, tag: &str) {
    let world = world(tool, tag);
    std::fs::write(world.home.join(LIVES), "").unwrap();
    let process = world.crashes_in_a_turn();
    let _daemon = Daemon::start_for_app(&world.root, &world.home);
    let mut client = app(&world.root);
    until("the row to say so", || {
        world.listed(&mut client)["detail"] == STILL
    });
    world.say(&mut client, "and then this");
    let stopped = client.call("session.stop", json!({"id": world.row()}));
    assert_eq!(stopped.unwrap(), json!({"stopped": true}));
    until("the turn to end", || !alive(process));
    until("the message that waited", || world.turns().len() == 2);
    std::thread::sleep(LONGER_THAN_THE_SETTLE);
    let turns = world.turns();
    assert!(turns[1].contains("and then this"), "{turns:?}");
    assert_eq!(turns.len(), 2, "a stopped turn isn't continued: {turns:?}");
}

#[test]
fn stop_ends_a_codex_turn_that_outlived_the_daemon() {
    stop_ends_a_turn_that_lives_on(CODEX, "tc-codex-stop");
}

#[test]
fn stop_ends_an_antigravity_turn_that_outlived_the_daemon() {
    stop_ends_a_turn_that_lives_on(AGY, "tc-agy-stop");
}

fn cluster_on(client: &mut Client) {
    let on = json!({"switch": "cluster", "on": true});
    client.call("settings.set_switch", on).unwrap();
}

#[test]
fn a_shell_job_reads_interrupted_after_the_daemon_was_killed() {
    let world = world(CODEX, "tc-shell");
    let mut daemon = Daemon::start_for_app(&world.root, &world.home);
    let mut client = app(&world.root);
    client
        .call("cluster.create", json!({"name": "e2e"}))
        .unwrap();
    cluster_on(&mut client);
    assert_eq!(world.shells_named(), json!([]));
    let pid = world.home.join("pid");
    let command = format!("echo $$ > '{}'; sleep 90", pid.display());
    let id = world.shell_job(&mut client, "tc-shell-1", &command);
    until("the shell to run", || world.process().is_some());
    let process = world.process().unwrap();
    assert_eq!(world.shells_named(), json!([format!("shell:{id}")]));
    let quiet = world.shell_job(&mut client, "tc-shell-2", "sleep 90");
    let both = world.shells_named();
    let both = both.as_array().unwrap();
    assert_eq!(both.len(), 2, "{both:?}");
    assert!(both.contains(&json!(format!("shell:{quiet}"))), "{both:?}");

    daemon.crash();
    let _daemon = Daemon::start_for_app(&world.root, &world.home);
    let mut client = app(&world.root);
    cluster_on(&mut client);
    until("the job to read interrupted", || {
        let status = client.call("cluster.status", json!({})).unwrap();
        let jobs = status["jobs"].as_array().cloned().unwrap_or_default();
        jobs.len() == 2 && jobs.iter().all(|j| j["state"] == "interrupted")
    });
    until("the shell to end", || !alive(process));
    let rows = client
        .call("sessions.list", json!({"tools": "all"}))
        .unwrap();
    let rows = rows.as_array().cloned().unwrap_or_default();
    let row = rows.iter().find(|r| r["id"] == format!("shell:{id}"));
    let row = row.expect("the job stays in the list");
    assert_eq!(row["label"], "Stopped", "{row}");
    assert_eq!(row["detail"], "Cut off when Notchling stopped", "{row}");
    assert_eq!(world.shells_named(), json!([]));
}
