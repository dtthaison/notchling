use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;

use notchling_local_api::{
    Allowlist, ApiError, Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle,
};
use serde_json::json;

use super::*;
use crate::testutil::Scratch;

type Running = (ServerHandle, JoinHandle<std::io::Result<()>>);

#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    moved: Condvar,
}

impl Gate {
    fn pass(&self) {
        let open = self.open.lock().unwrap();
        let wait = Duration::from_secs(20);
        let _ = self.moved.wait_timeout_while(open, wait, |open| !*open);
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.moved.notify_all();
    }
}

struct Fake {
    topics: &'static [&'static str],
    list: Value,
    during: Arc<OnceLock<(ServerHandle, Value)>>,
    asked: Arc<Mutex<Vec<Value>>>,
    gate: Option<Arc<Gate>>,
}

impl Handler for Fake {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == "sessions.list").then_some(OpSpec::AGENT_READ)
    }

    fn call(&self, _: &Caller, _: &str, args: &Value) -> Result<Value, ApiError> {
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(args.clone());
        if args.get("tools").is_none() {
            return Ok(json!([row("claude-job", "claude")]));
        }
        if let Some(gate) = &self.gate {
            gate.pass();
        }
        if let Some((handle, event)) = self.during.get() {
            handle.publish("sessions.others", "sessions.others", event);
        }
        Ok(self.list.clone())
    }

    fn topics(&self) -> &[&str] {
        self.topics
    }
}

const WITH_OTHERS: &[&str] = &["sessions", "sessions.others"];

fn row(id: &str, tool: &str) -> Value {
    json!({
        "id": id,
        "name": id,
        "project": "p",
        "cwd": "/w/p",
        "group": "completed",
        "label": "Idle",
        "sinceMs": 1_000,
        "target": {"resume": {"session_id": id, "cwd": "/w/p"}},
        "host": "Codex",
        "headless": false,
        "atPrompt": false,
        "tool": tool,
    })
}

fn elsewhere(mut row: Value) -> Value {
    row["elsewhere"] = json!(true);
    row
}

fn marked(mut row: Value) -> Value {
    row["delegated"] = json!(true);
    row
}

struct Daemon {
    running: Running,
    asked: Arc<Mutex<Vec<Value>>>,
}

impl Daemon {
    fn stop(self) {
        let (handle, thread) = self.running;
        handle.shutdown();
        thread.join().expect("server thread").expect("server ended");
    }

    fn publish(&self, data: &Value) {
        self.running
            .0
            .publish("sessions.others", "sessions.others", data);
    }
}

fn serve(
    socket: &Path,
    topics: &'static [&'static str],
    list: Value,
    during: Option<Value>,
) -> Daemon {
    serve_behind(None, socket, topics, list, during)
}

fn serve_behind(
    gate: Option<Arc<Gate>>,
    socket: &Path,
    topics: &'static [&'static str],
    list: Value,
    during: Option<Value>,
) -> Daemon {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let held = Arc::new(OnceLock::new());
    let server = Server::bind(
        ServerConfig {
            socket: socket.to_path_buf(),
            allowlist: Allowlist::empty(),
            events: None,
            version: "test".into(),
            limits: Limits::default(),
        },
        Arc::new(Fake {
            topics,
            list,
            during: held.clone(),
            asked: asked.clone(),
            gate,
        }),
    )
    .expect("bind");
    let running = server.spawn().expect("serve");
    if let Some(event) = during {
        let _ = held.set((running.0.clone(), event));
    }
    Daemon { running, asked }
}

fn follow(socket: &Path) -> SessionSource {
    SessionSource::start(SourceConfig {
        socket: socket.to_path_buf(),
        start: None,
        backoff: Backoff {
            first: Duration::from_millis(20),
            max: Duration::from_millis(80),
        },
        version: "test".into(),
        check_server: false,
    })
}

fn wait_for(source: &SessionSource, what: &str, ok: impl Fn(&View) -> bool) -> View {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let view = source.view();
        if ok(&view) {
            return view;
        }
        assert!(Instant::now() < end, "waited for {what}; saw {view:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn names(rows: &[Agent]) -> Vec<&str> {
    rows.iter().map(|a| a.id.as_str()).collect()
}

fn listed(view: &View) -> Option<(Vec<&str>, Vec<&str>)> {
    let others = view.others.as_ref()?;
    Some((names(&others.rows), names(&others.delegated)))
}

fn shows(view: &View, rows: &[&str]) -> bool {
    listed(view).is_some_and(|(shown, _)| shown == rows)
}

#[test]
fn the_first_list_keeps_delegated_jobs_apart() {
    let scratch = Scratch::new("ss-others");
    let socket = scratch.path().join(SOCKET_NAME);
    let list = json!([
        elsewhere(row("codex:a", "codex")),
        row("agy:b", "antigravity"),
        row("notchling:c", "notchling"),
        marked(row("codex:job", "codex")),
    ]);
    let daemon = serve(&socket, WITH_OTHERS, list, None);
    let source = follow(&socket);
    let view = wait_for(&source, "the first list", |v| v.others.is_some());
    let apart = view.others.as_ref().map(|others| others.elsewhere.clone());
    assert_eq!(apart.unwrap_or_default().iter().next().unwrap(), "codex:a");
    assert_eq!(
        listed(&view),
        Some((vec!["codex:a", "agy:b", "notchling:c"], vec!["codex:job"]))
    );
    assert!(daemon
        .asked
        .lock()
        .unwrap()
        .contains(&json!({"tools": "others", "delegated": true})));
    daemon.stop();
}

#[test]
fn an_event_replaces_both_lists_and_empty_lists_are_still_a_list() {
    let scratch = Scratch::new("ss-others-event");
    let socket = scratch.path().join(SOCKET_NAME);
    let daemon = serve(&socket, WITH_OTHERS, json!([row("codex:a", "codex")]), None);
    let source = follow(&socket);
    wait_for(&source, "the first list", |v| shows(v, &["codex:a"]));
    let before = source.generation();
    daemon.publish(&json!({
        "rows": [row("agy:b", "antigravity")],
        "delegated": [row("codex:job", "codex")],
    }));
    wait_for(&source, "the change", |v| {
        listed(v) == Some((vec!["agy:b"], vec!["codex:job"]))
    });
    assert!(source.generation() > before);
    daemon.publish(&json!({"rows": [], "delegated": []}));
    wait_for(&source, "no rows", |v| {
        listed(v) == Some((Vec::new(), Vec::new()))
    });
    daemon.stop();
}

#[test]
fn an_event_that_arrives_before_the_first_list_is_not_lost() {
    let scratch = Scratch::new("ss-others-early");
    let socket = scratch.path().join(SOCKET_NAME);
    let event = json!({"rows": [row("codex:new", "codex")], "delegated": []});
    let daemon = serve(
        &socket,
        WITH_OTHERS,
        json!([row("codex:old", "codex")]),
        Some(event),
    );
    let source = follow(&socket);
    wait_for(&source, "the event", |v| shows(v, &["codex:new"]));
    daemon.stop();
}

#[test]
fn a_slow_first_list_does_not_hold_up_the_link_and_shows_once_it_is_there() {
    let scratch = Scratch::new("ss-others-slow");
    let socket = scratch.path().join(SOCKET_NAME);
    let gate = Arc::new(Gate::default());
    let late = json!([row("codex:late", "codex")]);
    let daemon = serve_behind(Some(gate.clone()), &socket, WITH_OTHERS, late, None);
    let source = follow(&socket);
    let view = wait_for(&source, "the link", |v| v.link == Link::Daemon);
    assert_eq!(view.others, None);
    assert_eq!(names(view.agents.as_deref().unwrap_or(&[])), ["claude-job"]);
    gate.open();
    wait_for(&source, "the late list", |v| shows(v, &["codex:late"]));
    daemon.stop();
}

#[test]
fn a_late_first_list_does_not_replace_what_an_event_brought() {
    let source = SessionSource::attached();
    let of = |id: &str| Others::from_event(&json!({"rows": [row(id, "codex")]})).unwrap();
    source.shared.first_others(of("codex:first"));
    assert!(shows(&source.view(), &["codex:first"]));
    source.shared.set_others(Some(of("codex:event")));
    source.shared.first_others(of("codex:first"));
    assert!(shows(&source.view(), &["codex:event"]));
}

#[test]
fn a_daemon_without_the_topic_gives_none_and_the_rest_works() {
    let scratch = Scratch::new("ss-others-old");
    let socket = scratch.path().join(SOCKET_NAME);
    let daemon = serve(
        &socket,
        &["sessions"],
        json!([row("codex:a", "codex")]),
        None,
    );
    let source = follow(&socket);
    let view = wait_for(&source, "the list", |v| v.link == Link::Daemon);
    assert_eq!(view.others, None);
    assert_eq!(names(view.agents.as_deref().unwrap_or(&[])), ["claude-job"]);
    assert_eq!(daemon.asked.lock().unwrap().len(), 1);
    daemon.stop();
}

#[test]
fn a_lost_link_gives_none_and_a_new_link_the_new_daemons_list() {
    let scratch = Scratch::new("ss-others-lost");
    let socket = scratch.path().join(SOCKET_NAME);
    let daemon = serve(&socket, WITH_OTHERS, json!([row("codex:a", "codex")]), None);
    let source = follow(&socket);
    wait_for(&source, "the first list", |v| shows(v, &["codex:a"]));
    daemon.stop();
    let view = wait_for(&source, "the lost link", |v| v.link == Link::Down);
    assert_eq!(view.others, None);
    let daemon = serve(&socket, WITH_OTHERS, json!([row("codex:b", "codex")]), None);
    wait_for(&source, "the new list", |v| shows(v, &["codex:b"]));
    daemon.stop();
}

#[test]
fn a_removed_session_is_shown_again_once_a_later_list_brings_it_back() {
    let source = SessionSource::attached();
    let listing = |ids: &[&str]| {
        let rows: Vec<Value> = ids.iter().map(|id| row(id, "antigravity")).collect();
        Some(Others::from_event(&json!({"rows": rows})).unwrap())
    };
    let shown = |source: &SessionSource| {
        let view = source.view();
        let mut rows = view.others.map(|o| o.rows.to_vec()).unwrap_or_default();
        view.tools.overlay(&mut rows);
        rows.into_iter().map(|a| a.id).collect::<Vec<_>>()
    };
    source.shared.set_others(listing(&["agy:a"]));
    source.shared.apply(Event {
        event: topics::SESSION_CHANGED.to_string(),
        data: json!({"id": "agy:a", "row": null, "deleted": true}),
    });
    source.shared.set_others(listing(&["agy:a", "agy:b"]));
    assert_eq!(shown(&source), ["agy:b"], "a list from before the removal");
    source.shared.set_others(listing(&["agy:b"]));
    assert!(source.was_deleted("agy:a"));
    source.shared.set_others(listing(&["agy:a", "agy:b"]));
    assert_eq!(shown(&source), ["agy:a", "agy:b"]);
    assert!(!source.was_deleted("agy:a"));
}
