use super::*;
use crate::testutil::Scratch;
use notchling_local_api::{
    Allowlist, ApiError, Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle,
};
use std::sync::atomic::AtomicUsize;

const FIRST: Duration = Duration::from_millis(20);

#[derive(Clone, Default)]
struct Seen {
    fails: Arc<AtomicBool>,
    asked: Arc<AtomicUsize>,
}

impl Seen {
    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }

    fn fail(&self, fails: bool) {
        self.fails.store(fails, Ordering::SeqCst);
    }
}

struct Fake {
    seen: Seen,
    list: Value,
}

impl Handler for Fake {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == ops::SESSIONS_LIST).then_some(OpSpec::AGENT_READ)
    }

    fn call(&self, _: &Caller, _: &str, _: &Value) -> Result<Value, ApiError> {
        self.seen.asked.fetch_add(1, Ordering::SeqCst);
        match self.seen.fails.load(Ordering::SeqCst) {
            true => Err(ApiError::internal("the reply is over the line size cap")),
            false => Ok(self.list.clone()),
        }
    }

    fn topics(&self) -> &[&str] {
        &[topics::SESSIONS]
    }
}

fn row(id: &str, node: Option<&str>) -> Value {
    let mut row = serde_json::json!({
        "id": id, "name": id, "project": "p", "cwd": "/w", "group": "working",
        "label": "Working", "sinceMs": 1, "target": {"job": id}, "host": "Background",
        "headless": false,
    });
    if let Some(node) = node {
        row["node"] = serde_json::json!({"id": node, "name": node, "online": true});
    }
    row
}

struct Running {
    handle: ServerHandle,
    thread: Option<std::thread::JoinHandle<std::io::Result<()>>>,
    seen: Seen,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.handle.shutdown();
        let _ = self.thread.take().map(std::thread::JoinHandle::join);
    }
}

fn serve(socket: &Path, fails: bool, list: Value) -> Running {
    let seen = Seen::default();
    seen.fail(fails);
    let server = Server::bind(
        ServerConfig {
            socket: socket.to_path_buf(),
            allowlist: Allowlist::empty(),
            events: None,
            version: "test".into(),
            limits: Limits::default(),
        },
        Arc::new(Fake {
            seen: seen.clone(),
            list,
        }),
    )
    .unwrap();
    let (handle, thread) = server.spawn().unwrap();
    Running {
        handle,
        thread: Some(thread),
        seen,
    }
}

fn source(socket: &Path) -> SessionSource {
    SessionSource::start(SourceConfig {
        socket: socket.to_path_buf(),
        start: None,
        backoff: Backoff {
            first: FIRST,
            max: FIRST * 4,
        },
        version: "test".into(),
        check_server: false,
    })
}

fn wait_for(source: &SessionSource, what: &str, ok: impl Fn(&View) -> bool) -> View {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        let view = source.view();
        if ok(&view) {
            return view;
        }
        assert!(
            Instant::now() < end,
            "waited for {what}; saw {:?} {:?}",
            view.link,
            view.agents.map(|a| a.len())
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn ids(agents: &[Agent]) -> Vec<&str> {
    agents.iter().map(|a| a.id.as_str()).collect()
}

#[test]
fn an_error_on_the_first_list_keeps_the_connection_and_the_list_comes_later() {
    let scratch = Scratch::new("ss-first");
    let socket = scratch.path().join(SOCKET_NAME);
    let list = serde_json::json!([row("a", None), row("b", Some("mini"))]);
    let run = serve(&socket, true, list);
    let source = source(&socket);
    let view = wait_for(&source, "a connection", |v| v.link == Link::Daemon);
    assert_eq!(view.agents, None, "not known yet, never an empty list");
    let daemon = source.daemon().expect("a daemon");
    wait_for(&source, "more tries", |v| {
        assert_eq!((v.link, &v.agents), (Link::Daemon, &None));
        run.seen.asked() >= 3
    });
    run.seen.fail(false);
    let view = wait_for(&source, "the list", |v| {
        assert_eq!(v.link, Link::Daemon, "the connection is kept");
        v.agents.is_some()
    });
    assert_eq!(ids(&view.agents.unwrap()), ["a", "b"]);
    assert_eq!(source.daemon(), Some(daemon), "one connection all the time");
    let asked = run.seen.asked();
    std::thread::sleep(FIRST * 8);
    assert_eq!(run.seen.asked(), asked, "asked no more");
}

#[test]
fn a_change_fills_the_list_while_the_first_one_still_fails() {
    let scratch = Scratch::new("ss-fill");
    let socket = scratch.path().join(SOCKET_NAME);
    let run = serve(&socket, true, Value::Null);
    let source = source(&socket);
    wait_for(&source, "a connection", |v| v.link == Link::Daemon);
    let change = serde_json::json!([row("c", None)]);
    run.handle
        .publish(topics::SESSIONS, topics::SESSIONS_CHANGED, &change);
    let view = wait_for(&source, "the change", |v| v.agents.is_some());
    assert_eq!(ids(&view.agents.unwrap()), ["c"]);
    let before = run.seen.asked();
    wait_for(&source, "another try", |v| {
        assert_eq!(v.agents.as_deref().map(ids), Some(vec!["c"]));
        run.seen.asked() > before
    });
}

#[test]
fn a_list_known_before_a_restart_is_not_replaced_by_an_empty_one() {
    let scratch = Scratch::new("ss-again");
    let socket = scratch.path().join(SOCKET_NAME);
    let list = serde_json::json!([row("a", None)]);
    let first = serve(&socket, false, list.clone());
    let source = source(&socket);
    wait_for(&source, "the list", |v| v.agents.is_some());
    drop(first);
    wait_for(&source, "the lost link", |v| v.link != Link::Daemon);
    let run = serve(&socket, true, list);
    let known = |v: &View| {
        assert_ne!(v.agents.as_deref(), Some(&[][..]));
        v.agents.is_some()
    };
    wait_for(&source, "the connection again", |v| {
        assert!(!known(v));
        v.link == Link::Daemon
    });
    run.seen.fail(false);
    let view = wait_for(&source, "the list again", known);
    assert_eq!(ids(&view.agents.unwrap()), ["a"]);
}
