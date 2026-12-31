use super::*;
use crate::testutil::Scratch;
use notchling_local_api::{
    Allowlist, ApiError, Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle,
};
use std::net::Shutdown;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{channel, Receiver, Sender};

const FIRST: Duration = Duration::from_millis(500);
const SOON: Duration = Duration::from_secs(30);

struct OneSession(Mutex<Sender<()>>);

impl Handler for OneSession {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        [ops::SESSIONS_LIST, ops::CATALOG_GET]
            .contains(&op)
            .then_some(OpSpec::AGENT_READ)
    }

    fn call(&self, _: &Caller, op: &str, _: &Value) -> Result<Value, ApiError> {
        if op == ops::SESSIONS_LIST {
            return Ok(serde_json::json!([{
                "id": "a", "name": "a", "project": "p", "cwd": "w", "group": "working",
                "label": "Working", "sinceMs": 1, "target": {"job": "a"},
                "host": "Background", "headless": false,
            }]));
        }
        let _ = self.0.lock().unwrap().send(());
        Err(ApiError::bad_request("no models here"))
    }

    fn topics(&self) -> &[&str] {
        &[topics::SESSIONS]
    }
}

struct Door {
    scratch: Scratch,
    daemon: ServerHandle,
    came: Receiver<UnixStream>,
    asked: Receiver<()>,
}

struct Passing(UnixStream, UnixStream);

impl Passing {
    fn cut(self) {
        let _ = self.0.shutdown(Shutdown::Both);
        let _ = self.1.shutdown(Shutdown::Both);
    }
}

fn carry(from: &UnixStream, to: &UnixStream) {
    let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut from, &mut to);
        let _ = to.shutdown(Shutdown::Both);
    });
}

impl Door {
    fn new(name: &str) -> Door {
        let scratch = Scratch::new(name);
        let (tell, asked) = channel();
        let server = Server::bind(
            ServerConfig {
                socket: scratch.path().join("behind.sock"),
                allowlist: Allowlist::empty(),
                events: None,
                version: "test".into(),
                limits: Limits::default(),
            },
            Arc::new(OneSession(Mutex::new(tell))),
        )
        .unwrap();
        let daemon = server.spawn().unwrap().0;
        let listener = UnixListener::bind(scratch.path().join(SOCKET_NAME)).unwrap();
        let (arrived, came) = channel();
        std::thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                if arrived.send(stream).is_err() {
                    return;
                }
            }
        });
        Door {
            scratch,
            daemon,
            came,
            asked,
        }
    }

    fn source(&self) -> SessionSource {
        SessionSource::start(SourceConfig {
            socket: self.scratch.path().join(SOCKET_NAME),
            start: None,
            backoff: Backoff {
                first: FIRST,
                max: FIRST * 4,
            },
            version: "test".into(),
            check_server: false,
        })
    }

    fn next(&self) -> UnixStream {
        self.came.recv_timeout(SOON).expect("another connection")
    }

    fn pass(&self, client: UnixStream) -> Passing {
        let daemon = UnixStream::connect(self.scratch.path().join("behind.sock")).unwrap();
        carry(&client, &daemon);
        carry(&daemon, &client);
        for _ in CatalogTool::PROVIDERS {
            self.asked.recv_timeout(SOON).expect("the list was taken");
        }
        Passing(client, daemon)
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.daemon.shutdown();
        let _ = UnixStream::connect(self.scratch.path().join(SOCKET_NAME));
    }
}

fn shown(source: &SessionSource) -> (Link, Option<usize>, Option<&'static str>) {
    let view = source.view();
    (view.link, view.agents.as_ref().map(Vec::len), view.note())
}

const SERVED: (Link, Option<usize>, Option<&str>) = (Link::Daemon, Some(1), None);

#[test]
fn one_closed_connection_changes_nothing_and_a_second_one_soon_reads_as_a_restart() {
    let door = Door::new("ss-slip");
    let source = door.source();
    let first = door.pass(door.next());
    assert_eq!(shown(&source), SERVED);
    first.cut();
    let again = door.next();
    assert_eq!(shown(&source), SERVED, "the rows stay over one slip");
    let second = door.pass(again);
    assert_eq!(shown(&source), SERVED);
    second.cut();
    let last = door.next();
    let restarting = "Notchling is restarting its background service…";
    assert_eq!(shown(&source), (Link::Restarting, None, Some(restarting)));
    let _third = door.pass(last);
    assert_eq!(shown(&source), SERVED);
}

#[test]
fn a_daemon_that_does_not_answer_in_time_reads_as_slow_and_the_rows_stay() {
    let door = Door::new("ss-slowly");
    let source = door.source();
    let first = door.pass(door.next());
    assert_eq!(shown(&source), SERVED);
    first.cut();
    let _unanswered = door.next();
    let next = door.next();
    let slow = "Notchling is slow to answer…";
    assert_eq!(shown(&source), (Link::Slow, Some(1), Some(slow)));
    let _second = door.pass(next);
    assert_eq!(shown(&source), SERVED);
}
