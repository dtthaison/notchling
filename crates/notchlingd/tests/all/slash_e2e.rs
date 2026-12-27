use crate::common;

use common::model::{asks_for_a_summary, until, Fake, Summary, REFUSAL};
use common::verified::{run_helper, Session, Step};
use common::{connect, scratch, Daemon};
use notchling_agent::endpoints::{Registry, Saved, FILE};
use notchling_local_api::{topics, Client, ClientError, ClientKind, Event};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

const DEADLINE: Duration = Duration::from_secs(240);
const HELPER: &str = "slash_helper_runs_commands_as_the_session_process";
const HEAD: &str = "Summary of the earlier conversation:\n";
const NOTES: &str = "Folder: ";
const QUIET: Duration = Duration::from_millis(700);
const PAD: usize = 6_800;

static DAEMON: AtomicU32 = AtomicU32::new(0);

struct World {
    daemon: Daemon,
    root: PathBuf,
    home: PathBuf,
    folder: PathBuf,
    fake: Arc<Fake>,
    app: Client,
    events: Receiver<Result<Event, ClientError>>,
    seen: Vec<Value>,
    id: String,
}

fn app_of(root: &Path) -> Client {
    let mut app = connect(root, ClientKind::App);
    app.set_timeout(Duration::from_secs(30));
    app.call("settings.set_acting", json!({"on": true}))
        .unwrap();
    app
}

fn events_of(root: &Path) -> Receiver<Result<Event, ClientError>> {
    let mut client = connect(root, ClientKind::App);
    client.set_timeout(Duration::from_secs(30));
    client.subscribe(&[topics::TOOLS]).unwrap();
    client.into_events()
}

fn wait(what: &str, probe: impl FnMut() -> bool) {
    let mut probe = probe;
    until(what, || probe().then_some(())).unwrap();
}

fn roles(messages: &[Value]) -> Vec<&str> {
    messages.iter().filter_map(|m| m["role"].as_str()).collect()
}

fn said(message: &Value) -> String {
    match message["content"].as_str() {
        Some(text) => text.to_string(),
        None => message["content"].to_string(),
    }
}

fn messages(request: &Value) -> Vec<Value> {
    request["messages"].as_array().cloned().unwrap_or_default()
}

fn talk(messages: &[Value]) -> Vec<(String, String)> {
    let kept = |text: String| {
        let parts = text.split("\n\n").filter(|p| !p.starts_with(NOTES));
        parts.collect::<Vec<_>>().join("\n\n")
    };
    messages
        .iter()
        .map(|m| (m["role"].to_string(), kept(said(m))))
        .collect()
}

fn big(marker: &str) -> String {
    format!("{marker} {}", "x ".repeat(PAD).trim_end())
}

fn reason_of(error: ClientError) -> String {
    match error {
        ClientError::Api(api) => api.data.unwrap_or_default()["reason"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        other => panic!("not refused by the daemon: {other}"),
    }
}

impl World {
    fn open(dir: &Path) -> World {
        let root = dir.join("root");
        let home = common::home(dir);
        let folder = dir.join("project");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::create_dir_all(root.join("notchling")).unwrap();
        let fake = Fake::start(&folder);
        let mut endpoints = Registry::default();
        let mut saved = Saved::new("fake", "custom", &fake.url);
        saved.models = vec!["fake-a".into()];
        endpoints.upsert(saved);
        endpoints.save(&root.join("notchling").join(FILE)).unwrap();
        let daemon = Daemon::start_for_app(&root, &home);
        DAEMON.store(daemon.pid().unwrap_or(0), Ordering::SeqCst);
        let app = app_of(&root);
        let events = events_of(&root);
        World {
            daemon,
            root,
            home,
            folder,
            fake,
            app,
            events,
            seen: Vec::new(),
            id: String::new(),
        }
    }

    fn start(&mut self) {
        let args = json!({"tool": "notchling", "folder": self.folder, "endpoint": "fake",
            "model": "fake-a", "mode": "ask"});
        let reply = self.app.call("session.new", args).unwrap();
        self.id = reply["session"].as_str().expect("a session").to_string();
        wait("the host to open", || self.state()["open"] == true);
    }

    fn state(&mut self) -> Value {
        let args = json!({"id": self.id});
        self.app.call("agent.state", args).unwrap_or_default()
    }

    fn idle(&mut self) {
        wait("the session to be idle", || {
            let state = self.state();
            state["open"] == true && state["working"] == false
        });
    }

    fn transcript(&self) -> String {
        let name = format!("{}.jsonl", self.id.trim_start_matches("notchling:"));
        let mut todo = vec![self.root.join("notchling/agent/sessions")];
        while let Some(dir) = todo.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    todo.push(path);
                } else if path.file_name().is_some_and(|n| *n == *name) {
                    return std::fs::read_to_string(path).unwrap_or_default();
                }
            }
        }
        String::new()
    }

    fn turns_ending(&self, needle: &str) -> Vec<Vec<Value>> {
        self.fake
            .requests()
            .iter()
            .filter(|request| !asks_for_a_summary(request))
            .map(messages)
            .filter(|m| m.last().is_some_and(|last| said(last).contains(needle)))
            .collect()
    }

    fn summaries(&self) -> Vec<Vec<Value>> {
        let requests = self.fake.requests();
        let asked = requests.iter().filter(|r| asks_for_a_summary(r));
        asked.map(messages).collect()
    }

    fn send(&mut self, text: &str) -> Value {
        let args = json!({"id": self.id, "text": text});
        self.app.call("session.send", args).unwrap()
    }

    fn answered(&mut self, marker: &str) -> Vec<Value> {
        wait(&format!("{marker} to reach the model"), || {
            !self.turns_ending(marker).is_empty()
        });
        let reply = format!("ok: {marker}");
        wait(&format!("the reply to {marker}"), || {
            self.transcript().contains(&reply)
        });
        self.idle();
        self.turns_ending(marker).remove(0)
    }

    fn turn(&mut self, text: &str) -> Vec<Value> {
        self.send(text);
        let marker: Vec<&str> = text.split(' ').take(2).collect();
        self.answered(&marker.join(" "))
    }

    fn command(&mut self, command: &str) -> Result<Value, ClientError> {
        let args = json!({"id": self.id, "command": command});
        self.app.call("session.command", args)
    }

    fn compact_held(&mut self) -> JoinHandle<Result<Value, ClientError>> {
        self.fake.summarize(Summary::Held);
        let (mut client, id) = (app_of(&self.root), self.id.clone());
        let asked = std::thread::spawn(move || {
            client.call("session.command", json!({"id": id, "command": "/compact"}))
        });
        wait("the summary to be held at the model", || {
            self.fake.holding() > 0 && self.state()["working"] == true
        });
        asked
    }

    fn changes(&mut self) -> Vec<Value> {
        while let Ok(Ok(event)) = self.events.try_recv() {
            if event.event == topics::SESSION_CHANGED && event.data["id"] == self.id {
                self.seen.push(event.data);
            }
        }
        self.seen.clone()
    }

    fn compactions(&mut self) -> Vec<Value> {
        let changes = self.changes().into_iter();
        changes.filter(|c| c["change"] == "compacted").collect()
    }

    fn compaction(&mut self, number: usize) -> Value {
        wait(&format!("compacted event {number}"), || {
            self.compactions().len() >= number
        });
        std::thread::sleep(QUIET);
        let all = self.compactions();
        assert_eq!(all.len(), number, "one event a compaction: {all:?}");
        all[number - 1].clone()
    }

    fn restart(&mut self) {
        self.daemon.crash();
        self.daemon = Daemon::start_for_app(&self.root, &self.home);
        DAEMON.store(self.daemon.pid().unwrap_or(0), Ordering::SeqCst);
        self.app = app_of(&self.root);
        self.events = events_of(&self.root);
    }

    fn unchanged_by_it(&mut self, before: &[Value], reply: &str, next: &str) -> Vec<Value> {
        let after = self.turn(next);
        assert_eq!(after.len(), before.len() + 2, "{:?}", roles(&after));
        assert_eq!(talk(&after[..before.len()]), talk(before));
        assert_eq!(said(&after[before.len()]), format!("ok: {reply}"));
        assert!(after.iter().any(|m| said(m).contains(NOTES)), "no notes");
        after
    }
}

fn the_list_names_every_command_and_its_route(world: &mut World) {
    let args = json!({"id": world.id});
    let listed = world.app.call("session.commands", args).unwrap();
    let rows = listed["commands"].as_array().expect("commands").clone();
    let names: Vec<&str> = rows.iter().filter_map(|c| c["name"].as_str()).collect();
    assert_eq!(names.len(), rows.len(), "{listed}");
    for row in &rows {
        let route = row["route"].as_str().unwrap_or_default();
        assert!(
            ["message", "terminal", "option", "app", "compact"].contains(&route),
            "{row}"
        );
    }
    let compact = rows
        .iter()
        .find(|c| c["name"] == "compact")
        .expect("compact");
    assert_eq!(compact["route"], "compact", "{compact}");
    assert_eq!(compact["available"], true, "{compact}");

    let session = Session {
        root: &world.root,
        home: &world.home,
        helper: HELPER,
        bin: env!("CARGO_BIN_EXE_notchling"),
        folder: Some(&world.folder),
        job: false,
        step_timeout: Duration::from_secs(20),
    };
    let ran = session.run(&[Step::args(&["session", "commands", &world.id])]);
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0]["code"], 0, "{ran:?}");
    let printed: Vec<&str> = ran[0]["out"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix('/')?.split(' ').next())
        .collect();
    assert_eq!(printed, names, "{ran:?}");
}

fn compact_leaves_the_summary_in_place_of_the_old_turns(world: &mut World) {
    let done = world.command("/compact").unwrap();
    assert_eq!(done, json!({"sent": true}));
    let event = world.compaction(1);
    assert_eq!(event["compacted"], true, "{event}");
    assert_eq!(event["stop"], "end_turn", "{event}");
    assert!(event.get("error").is_none(), "{event}");
    let changes = world.changes();
    let started = changes
        .iter()
        .position(|c| c["change"] == "working" && c["kind"] == "compact");
    let ended = changes.iter().position(|c| c["change"] == "compacted");
    assert!(started.is_some() && started < ended, "{changes:?}");

    let summaries = world.summaries();
    assert_eq!(summaries.len(), 1);
    let earlier = said(&summaries[0][1]);
    assert!(earlier.contains("ALPHA one"), "{earlier}");
    assert!(earlier.contains("BRAVO two"), "{earlier}");

    let after = world.turn("DELTA four");
    assert_eq!(roles(&after), ["system", "user", "assistant", "user"]);
    assert!(said(&after[1]).starts_with(&format!("{HEAD}SUMMARY-1 ")));
    assert!(said(&after[2]).starts_with("ok: CHARLIE three"));
    let all = json!(after).to_string();
    assert!(!all.contains("ok: ALPHA"), "an old reply was sent again");
    assert!(!all.contains("ok: BRAVO"), "an old reply was sent again");
}

fn a_message_sent_while_it_compacts_waits_for_it(world: &mut World) {
    let asked = world.compact_held();
    let sent = world.send("ECHO during");
    let outbox = sent["outboxId"]
        .as_str()
        .expect("an outbox row")
        .to_string();
    std::thread::sleep(QUIET * 2);
    assert!(world.turns_ending("ECHO during").is_empty());
    let args = json!({"session": world.id});
    let waiting = world.app.call("outbox.list", args).unwrap();
    assert!(waiting.to_string().contains(&outbox), "{waiting}");
    world.fake.release();
    let turn = world.answered("ECHO during");
    assert_eq!(asked.join().unwrap().unwrap(), json!({"sent": true}));
    assert_eq!(world.compaction(2)["compacted"], true);
    assert!(said(&turn[1]).starts_with(&format!("{HEAD}SUMMARY-2 ")));
    std::thread::sleep(QUIET * 2);
    assert_eq!(world.turns_ending("ECHO during").len(), 1, "answered once");
}

fn a_refused_summary_changes_nothing_and_says_why(world: &mut World) {
    let before = world.turn("FOXTROT before");
    world.fake.summarize(Summary::Refused);
    let error = world.command("/compact").unwrap_err().to_string();
    assert!(error.contains(REFUSAL), "{error}");
    let event = world.compaction(3);
    assert_eq!(event["compacted"], false, "{event}");
    let why = event["error"].as_str().unwrap_or_default();
    assert!(why.contains(REFUSAL), "{event}");
    world.unchanged_by_it(&before, "FOXTROT before", "GOLF after");
}

fn stop_ends_a_compaction_and_changes_nothing(world: &mut World) {
    for (number, op, next) in [
        (4, "session.interrupt", "HOTEL interrupted"),
        (5, "session.stop", "INDIA stopped"),
    ] {
        let last = format!("JULIETT {number}");
        let before = world.turn(&last);
        let asked = world.compact_held();
        let args = json!({"id": world.id});
        world.app.call(op, args).unwrap();
        let event = world.compaction(number);
        assert_eq!(event["stop"], "cancelled", "{op}: {event}");
        assert_ne!(event["compacted"], true, "{op}: {event}");
        assert!(event.get("error").is_none(), "{op}: {event}");
        world.fake.release();
        asked
            .join()
            .unwrap()
            .unwrap_or_else(|e| panic!("{op}: {e}"));
        world.fake.summarize(Summary::Given);
        world.unchanged_by_it(&before, &last, next);
    }
}

fn commands_it_cannot_run_are_refused(world: &mut World) {
    let asked = world.fake.requests().len();
    let unknown = world.command("/nonsense now").unwrap_err();
    assert_eq!(reason_of(unknown), "unknown_command");
    let terminal = world.command("/todos").unwrap_err();
    assert_eq!(reason_of(terminal), "needs_terminal");
    std::thread::sleep(QUIET * 2);
    assert_eq!(world.fake.requests().len(), asked);
    let args = json!({"session": world.id});
    let waiting = world.app.call("outbox.list", args).unwrap();
    assert!(!waiting.to_string().contains("nonsense"), "{waiting}");
    assert!(!waiting.to_string().contains("todos"), "{waiting}");
}

fn a_restart_right_after_goes_on_from_the_summary(world: &mut World) {
    world.turn(&big("KILO last"));
    world.fake.summarize(Summary::Given);
    assert_eq!(world.command("/compact").unwrap(), json!({"sent": true}));
    assert_eq!(world.compaction(6)["compacted"], true);
    let number = world.summaries().len();
    world.restart();
    let after = world.turn("LIMA restarted");
    assert_eq!(roles(&after), ["system", "user", "assistant", "user"]);
    assert!(said(&after[1]).starts_with(&format!("{HEAD}SUMMARY-{number} ")));
    assert!(said(&after[2]).starts_with("ok: KILO last"));
    let all = json!(world.fake.requests()).to_string();
    assert!(!all.contains("/nonsense"), "a refused command was sent");
    assert!(!all.contains("/todos"), "a refused command was sent");
}

#[test]
fn slash_helper_runs_commands_as_the_session_process() {
    run_helper();
}

#[test]
fn slash_commands_and_compact_work_end_to_end() {
    let (_alive, watched) = channel::<()>();
    let dir = scratch("slash");
    let folder = dir.0.clone();
    std::thread::spawn(move || {
        if watched.recv_timeout(DEADLINE) != Err(RecvTimeoutError::Timeout) {
            return;
        }
        eprintln!("slash_e2e ran past its deadline");
        common::kill_tree(DAEMON.load(Ordering::SeqCst));
        let _ = std::fs::remove_dir_all(folder);
        std::process::exit(3);
    });
    let mut world = World::open(&dir.0);
    world.start();
    world.turn("ALPHA one");
    world.turn("BRAVO two");
    world.turn(&big("CHARLIE three"));

    the_list_names_every_command_and_its_route(&mut world);
    compact_leaves_the_summary_in_place_of_the_old_turns(&mut world);
    a_message_sent_while_it_compacts_waits_for_it(&mut world);
    a_refused_summary_changes_nothing_and_says_why(&mut world);
    stop_ends_a_compaction_and_changes_nothing(&mut world);
    commands_it_cannot_run_are_refused(&mut world);
    a_restart_right_after_goes_on_from_the_summary(&mut world);
}
