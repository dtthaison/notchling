#![cfg(unix)]

use super::*;
use crate::testutil::Scratch;
use notchling_local_api::{
    Allowlist, ApiError, Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle,
};
use std::os::unix::net::UnixListener;
use std::sync::atomic::AtomicUsize;

const FIRST: Duration = Duration::from_millis(20);

struct NoSessions;

impl Handler for NoSessions {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == ops::SESSIONS_LIST).then_some(OpSpec::AGENT_READ)
    }

    fn call(&self, _: &Caller, _: &str, _: &Value) -> Result<Value, ApiError> {
        Ok(Value::Array(Vec::new()))
    }

    fn topics(&self) -> &[&str] {
        &[topics::SESSIONS]
    }
}

fn serve(socket: &Path) -> ServerHandle {
    let server = Server::bind(
        ServerConfig {
            socket: socket.to_path_buf(),
            allowlist: Allowlist::empty(),
            events: None,
            version: "test".into(),
            limits: Limits::default(),
        },
        Arc::new(NoSessions),
    )
    .unwrap();
    server.spawn().unwrap().0
}

struct Closes {
    accepted: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    socket: PathBuf,
}

impl Closes {
    fn at(socket: &Path) -> Closes {
        let listener = UnixListener::bind(socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let (accepted, stop) = (
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let thread = {
            let (accepted, stop) = (accepted.clone(), stop.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok(_) => {
                            accepted.fetch_add(1, Ordering::SeqCst);
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(1)),
                    }
                }
            })
        };
        Closes {
            accepted,
            stop,
            thread: Some(thread),
            socket: socket.to_path_buf(),
        }
    }

    fn end(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.thread.take().map(std::thread::JoinHandle::join);
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn source(socket: &Path, held: &Arc<Mutex<Vec<ServerHandle>>>) -> SessionSource {
    let held = held.clone();
    SessionSource::start(SourceConfig {
        socket: socket.to_path_buf(),
        start: Some(Arc::new(move |socket: &Path| {
            held.lock().unwrap().push(serve(socket));
            Ok(Started::Spawned)
        })),
        backoff: Backoff {
            first: FIRST,
            max: FIRST * 4,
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
        assert!(
            Instant::now() < end,
            "waited for {what}; saw {:?}",
            view.link
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_daemon_that_closes_every_connection_reads_as_reconnecting_and_the_next_one_is_used() {
    let scratch = Scratch::new("ss-closes");
    let socket = scratch.path().join(SOCKET_NAME);
    let closes = Closes::at(&socket);
    let held = Arc::new(Mutex::new(Vec::new()));
    let began = Instant::now();
    let source = source(&socket, &held);
    let view = wait_for(&source, "the note", |v| {
        v.note() == Some(notchling_locale::chat::daemon_reconnecting())
    });
    assert_eq!(view.link, Link::Reconnecting);
    assert!(began.elapsed() >= FIRST * 15, "a short slip says nothing");
    let before = closes.accepted.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(800));
    let tries = closes.accepted.load(Ordering::SeqCst) - before;
    assert!((2..=20).contains(&tries), "{tries} tries in 0.8 s");
    assert!(
        held.lock().unwrap().is_empty(),
        "nothing is started over it"
    );

    closes.end();
    wait_for(&source, "the next daemon", |v| v.link == Link::Daemon);
    assert_eq!(held.lock().unwrap().len(), 1);
}

#[test]
fn a_daemon_that_ended_long_after_its_start_is_started_again() {
    let scratch = Scratch::new("ss-again");
    let socket = scratch.path().join(SOCKET_NAME);
    let held: Arc<Mutex<Vec<ServerHandle>>> = Arc::new(Mutex::new(Vec::new()));
    let source = source(&socket, &held);
    wait_for(&source, "the first daemon", |v| v.link == Link::Daemon);
    std::thread::sleep(FIRST * 65);
    held.lock().unwrap()[0].shutdown();
    let end = Instant::now() + Duration::from_secs(10);
    while held.lock().unwrap().len() < 2 {
        assert!(Instant::now() < end, "the daemon was not started again");
        std::thread::sleep(Duration::from_millis(10));
    }
    wait_for(&source, "the second daemon", |v| v.link == Link::Daemon);
}
