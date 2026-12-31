#![cfg(unix)]

use crate::client::{Client, ConnectOptions};
use crate::server::{
    AgentIdentity, Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle,
};
use crate::testutil::{field_text, TempDir};
use crate::tier::Allowlist;
use crate::wire::{ApiError, ClientKind};
use notchling_events::field::FieldValue;
use notchling_events::MemorySink;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const HELLO: &[u8] =
    b"{\"id\":1,\"op\":\"hello\",\"args\":{\"client\":\"cli\",\"version\":\"0.1.0\",\"api\":1}}\n";
const FOLLOW: &[u8] =
    b"{\"id\":2,\"op\":\"events.subscribe\",\"args\":{\"topics\":[\"sessions\"]}}\n";

const PANIC: &[u8] = b"{\"id\":3,\"op\":\"panic\",\"args\":{}}\n";

type Step = fn(&mut UnixStream);

const HALF_A_MINUTE: Duration = Duration::from_millis(600);

#[derive(Default)]
struct Moody {
    panics_at_hello: AtomicBool,
    let_go: AtomicBool,
    stuck: AtomicUsize,
}

impl Handler for Moody {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        matches!(op, "echo" | "big" | "slow" | "stuck" | "panic").then_some(OpSpec::AGENT_ACTS)
    }

    fn call(&self, _: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            "big" => Ok(json!("x".repeat(900_000))),
            "slow" => {
                std::thread::sleep(Duration::from_millis(30));
                Ok(json!("done"))
            }
            "stuck" => {
                self.stuck.fetch_add(1, Ordering::SeqCst);
                let deadline = Instant::now() + Duration::from_secs(60);
                while !self.let_go.load(Ordering::SeqCst) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(json!("done"))
            }
            "panic" => panic!("a handler bug"),
            _ => Ok(args.clone()),
        }
    }

    fn identity_of(&self, _: u32) -> AgentIdentity {
        assert!(
            !self.panics_at_hello.load(Ordering::SeqCst),
            "an identity bug"
        );
        AgentIdentity::shell()
    }

    fn topics(&self) -> &[&str] {
        &["sessions"]
    }

    fn known_ops(&self) -> &[&'static str] {
        &["echo", "big", "slow", "stuck", "panic"]
    }
}

struct Running {
    _dir: TempDir,
    socket: PathBuf,
    handler: Arc<Moody>,
    handle: ServerHandle,
    sink: Arc<MemorySink>,
    thread: Option<JoinHandle<std::io::Result<()>>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.handle.shutdown();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn start() -> Running {
    start_with(
        Limits::default().max_clients,
        Limits::default().app_reserved,
    )
}

fn start_with(max_clients: usize, app_reserved: usize) -> Running {
    let sink = Arc::new(MemorySink::new());
    let dir = TempDir::new("srv-slots");
    let socket = dir.path().join("run/notchlingd.sock");
    let handler = Arc::new(Moody::default());
    let server = Server::bind(
        ServerConfig {
            socket: socket.clone(),
            allowlist: Allowlist::empty(),
            events: Some(sink.clone()),
            version: "9.9.9".into(),
            limits: Limits {
                max_clients,
                app_reserved,
                hello_within: Duration::from_millis(400),
                line_within: Duration::from_millis(400),
                write_within: Duration::from_millis(400),
                queue: 4,
                tick: Duration::from_millis(50),
                serves_nobody_after: HALF_A_MINUTE,
                ..Limits::default()
            },
        },
        handler.clone(),
    )
    .unwrap();
    let (handle, thread) = server.spawn().unwrap();
    Running {
        _dir: dir,
        socket,
        handler,
        handle,
        sink,
        thread: Some(thread),
    }
}

impl Running {
    fn raw(&self) -> UnixStream {
        let stream = UnixStream::connect(&self.socket).unwrap();
        let wait = Some(Duration::from_secs(3));
        let _ = stream.set_read_timeout(wait);
        let _ = stream.set_write_timeout(wait);
        stream
    }

    fn open(&self) -> u64 {
        self.handle.status().connections.unwrap().open
    }

    fn without_threads(&self, name: Option<&'static str>) {
        *self.handle.shared.no_threads.lock().unwrap() = name;
    }

    fn closed_at_once(&self) -> bool {
        let mut stream = self.raw();
        let asked = Instant::now();
        let _ = stream.write_all(HELLO);
        let mut some = [0u8; 64];
        let heard = stream.read(&mut some);
        !matches!(heard, Ok(n) if n > 0) && asked.elapsed() < Duration::from_secs(2)
    }

    fn close_for(&self, wait: Duration) {
        let began = Instant::now();
        let seats = self.open();
        let mut closed = 0;
        while closed < 8 || began.elapsed() < wait * 2 {
            assert!(self.closed_at_once());
            closed += 1;
            std::thread::sleep(wait / 20);
            self.wait_for_seats(seats);
        }
    }

    fn wait_for_seats(&self, seats: u64) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.open() != seats && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn closes_until_it_serves_nobody(&self) -> bool {
        (0..10).any(|_| {
            self.close_for(HALF_A_MINUTE);
            self.handle.serves_nobody()
        })
    }

    fn unserved(&self) -> u64 {
        self.handle.status().connections.unwrap().unserved
    }

    fn told(&self) -> Vec<String> {
        self.sink
            .events()
            .iter()
            .filter(|event| event.spec.name == "api.unserved")
            .filter_map(|event| field_text(event, "why"))
            .collect()
    }

    fn told_closed(&self) -> u64 {
        self.sink
            .events()
            .iter()
            .filter(|event| event.spec.name == "api.unserved")
            .filter_map(|event| match event.fields.get("closed") {
                Some(FieldValue::UInt(closed)) => Some(*closed),
                _ => None,
            })
            .sum()
    }

    fn in_stuck_handlers(&self, clients: usize) -> Vec<UnixStream> {
        let held = (0..clients)
            .map(|_| {
                let mut stream = self.raw();
                say(&mut stream, HELLO);
                hear(&mut stream);
                say(&mut stream, b"{\"id\":3,\"op\":\"stuck\",\"args\":{}}\n");
                stream
            })
            .collect();
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.handler.stuck.load(Ordering::SeqCst) < clients && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(self.handler.stuck.load(Ordering::SeqCst), clients);
        held
    }

    fn wait_for_unserved(&self, want: u64) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while (self.unserved() < want || (want > 0 && self.told().is_empty()))
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(self.unserved(), want);
    }

    fn all_given_back(&self, step: &str) {
        let mut last_in_line = self.raw();
        say(&mut last_in_line, HELLO);
        hear(&mut last_in_line);
        drop(last_in_line);
        let deadline = Instant::now() + Duration::from_secs(20);
        while (self.open() != 0 || self.handle.connections() != 0) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(self.open(), 0, "slots kept after: {step}");
        assert_eq!(self.handle.connections(), 0, "hub entries after: {step}");
    }

    fn still_serves(&self, step: &str) {
        let options = ConnectOptions {
            check_server: false,
            ..ConnectOptions::default()
        };
        let mut client =
            Client::connect_with(&self.socket, ClientKind::Cli, "0.1.0", &options).expect(step);
        assert_eq!(client.call("echo", json!({"a": 1})).unwrap()["a"], 1);
    }
}

fn say(stream: &mut UnixStream, line: &[u8]) {
    let _ = stream.write_all(line);
}

fn hear(stream: &mut UnixStream) {
    let mut some = [0u8; 256];
    let _ = stream.read(&mut some);
}

#[test]
fn every_way_a_client_can_vanish_gives_its_slot_back() {
    let run = start();
    let steps: [(&str, Step); 9] = [
        ("before hello", |_| {}),
        ("inside hello", |s| say(s, &HELLO[..20])),
        ("after hello, reply unread", |s| say(s, HELLO)),
        ("with a bad hello", |s| say(s, b"nonsense\n")),
        ("after the hello reply", |s| {
            say(s, HELLO);
            hear(s);
        }),
        ("during a call", |s| {
            say(s, HELLO);
            hear(s);
            say(s, b"{\"id\":3,\"op\":\"slow\",\"args\":{}}\n");
        }),
        ("during a big reply", |s| {
            say(s, HELLO);
            hear(s);
            say(s, b"{\"id\":3,\"op\":\"big\",\"args\":{}}\n");
            hear(s);
        }),
        ("while following a topic", |s| {
            say(s, HELLO);
            say(s, FOLLOW);
            hear(s);
        }),
        ("after a handler panic", |s| {
            say(s, HELLO);
            hear(s);
            say(s, b"{\"id\":3,\"op\":\"panic\",\"args\":{}}\n");
        }),
    ];
    for (step, act) in steps {
        for _ in 0..20 {
            let mut stream = run.raw();
            act(&mut stream);
            drop(stream);
        }
        run.all_given_back(step);
        run.still_serves(step);
    }
}

#[test]
fn followers_that_never_read_are_closed_and_give_their_slots_back() {
    let run = start();
    let mut held = Vec::new();
    for _ in 0..12 {
        let mut stream = run.raw();
        say(&mut stream, HELLO);
        say(&mut stream, FOLLOW);
        held.push(stream);
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while !run.handle.followed("sessions") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let pad = json!("x".repeat(200_000));
    for _ in 0..40 {
        run.handle.publish("sessions", "sessions.changed", &pad);
        std::thread::sleep(Duration::from_millis(20));
    }
    run.all_given_back("a full queue");
    run.still_serves("a full queue");
    drop(held);
}

#[test]
fn hundreds_of_clients_at_once_leave_no_slot_taken() {
    let run = start();
    let threads: Vec<_> = (0..40)
        .map(|n| {
            let socket = run.socket.clone();
            std::thread::spawn(move || {
                for turn in 0..25 {
                    let Ok(mut stream) = UnixStream::connect(&socket) else {
                        continue;
                    };
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                    match (n + turn) % 5 {
                        0 => {}
                        1 => say(&mut stream, HELLO),
                        2 => {
                            say(&mut stream, HELLO);
                            hear(&mut stream);
                        }
                        3 => {
                            say(&mut stream, HELLO);
                            say(&mut stream, FOLLOW);
                            hear(&mut stream);
                        }
                        _ => {
                            say(&mut stream, HELLO);
                            hear(&mut stream);
                            say(&mut stream, b"{\"id\":3,\"op\":\"panic\",\"args\":{}}\n");
                            hear(&mut stream);
                        }
                    }
                }
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    run.all_given_back("a crowd of a thousand");
    run.still_serves("a crowd of a thousand");
}

#[test]
fn a_panic_while_the_caller_is_identified_gives_the_slot_back() {
    let run = start();
    run.handler.panics_at_hello.store(true, Ordering::SeqCst);
    for _ in 0..100 {
        let mut stream = run.raw();
        say(&mut stream, HELLO);
        hear(&mut stream);
    }
    run.all_given_back("a panic at hello");
    run.handler.panics_at_hello.store(false, Ordering::SeqCst);
    run.still_serves("a panic at hello");
}

#[test]
fn a_connection_that_gets_no_thread_is_counted_and_told_once() {
    for name in [crate::server::CONN_THREAD, crate::server::WRITE_THREAD] {
        let run = start();
        run.without_threads(Some(name));
        for _ in 0..12 {
            assert!(run.closed_at_once(), "{name}");
        }
        run.wait_for_unserved(12);
        assert_eq!(run.told(), ["no_thread"], "{name}");
        run.all_given_back(name);
        run.without_threads(None);
        run.still_serves(name);
    }
}

#[test]
fn a_daemon_that_closes_every_connection_serves_nobody_until_one_is_served() {
    let run = start();
    let mut held = run.raw();
    say(&mut held, HELLO);
    say(&mut held, FOLLOW);
    hear(&mut held);
    run.without_threads(Some(crate::server::WRITE_THREAD));
    assert!(run.closed_at_once());
    assert!(!run.handle.serves_nobody(), "not for long enough yet");
    assert!(run.closes_until_it_serves_nobody());
    run.without_threads(None);
    run.still_serves("threads are back");
    assert!(!run.handle.serves_nobody());
    drop(held);
}

#[test]
fn a_daemon_that_answers_hello_and_nothing_else_serves_nobody() {
    let run = start();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !run.handle.serves_nobody() {
        assert!(Instant::now() < deadline, "{} closed", run.unserved());
        let mut stream = run.raw();
        say(&mut stream, HELLO);
        hear(&mut stream);
        say(&mut stream, PANIC);
        hear(&mut stream);
        run.wait_for_seats(0);
        std::thread::sleep(HALF_A_MINUTE / 20);
    }
    assert_eq!(run.told(), ["failed"]);
    run.still_serves("a request is answered");
    assert!(!run.handle.serves_nobody());
}

#[test]
fn full_slots_are_told_and_a_daemon_full_of_live_clients_goes_on() {
    let run = start_with(4, 1);
    let mut held = Vec::new();
    for _ in 0..3 {
        let mut stream = run.raw();
        say(&mut stream, HELLO);
        say(&mut stream, FOLLOW);
        hear(&mut stream);
        held.push(stream);
    }
    run.close_for(HALF_A_MINUTE);
    assert_eq!(run.told(), ["kept_for_app"]);
    assert!(!run.handle.serves_nobody(), "it serves three others");
    let seats = run.handle.status().connections.unwrap();
    assert_eq!((seats.open, seats.limit), (3, 4));
    drop(held);
    run.all_given_back("a full house");
    run.still_serves("a full house");

    let none = start_with(0, 0);
    assert!(none.closed_at_once());
    none.wait_for_unserved(1);
    assert_eq!(none.told(), ["slots_full"]);
}

#[test]
fn handlers_stuck_behind_clients_that_left_are_serving_nobody() {
    let run = start();
    drop(run.in_stuck_handlers(60));
    assert!(
        run.closes_until_it_serves_nobody(),
        "all sixty clients are gone"
    );
    assert_eq!(run.told(), ["kept_for_app"]);
    assert_eq!(run.open(), 60);
    run.handler.let_go.store(true, Ordering::SeqCst);
    run.all_given_back("stuck handlers");
    run.still_serves("stuck handlers");
    assert!(!run.handle.serves_nobody());
}

#[test]
fn handlers_whose_clients_wait_keep_the_daemon_alive_even_when_a_few_left() {
    let run = start();
    let mut held = run.in_stuck_handlers(60);
    run.close_for(HALF_A_MINUTE);
    assert!(!run.handle.serves_nobody(), "sixty clients wait");
    held.truncate(55);
    run.close_for(HALF_A_MINUTE);
    assert!(!run.handle.serves_nobody(), "fifty-five still wait");
    held.truncate(4);
    assert!(
        run.closes_until_it_serves_nobody(),
        "four of sixty are left"
    );
    run.handler.let_go.store(true, Ordering::SeqCst);
}

#[test]
fn a_server_that_stops_tells_every_close_it_had_not_told_yet() {
    let mut run = start();
    run.without_threads(Some(crate::server::CONN_THREAD));
    for _ in 0..12 {
        assert!(run.closed_at_once());
    }
    run.wait_for_unserved(12);
    assert_eq!(run.told_closed(), 1, "the rest waits a minute");
    run.handle.shutdown();
    run.thread.take().unwrap().join().unwrap().unwrap();
    assert_eq!(run.told_closed(), 12);
}

#[test]
fn a_panic_is_told_until_a_request_after_hello_was_answered() {
    let run = start();
    let mut stream = run.raw();
    say(&mut stream, HELLO);
    hear(&mut stream);
    say(&mut stream, FOLLOW);
    hear(&mut stream);
    say(&mut stream, PANIC);
    hear(&mut stream);
    run.all_given_back("a panic after a request was answered");
    assert_eq!(run.unserved(), 0);
    run.handler.panics_at_hello.store(true, Ordering::SeqCst);
    assert!(run.closed_at_once());
    run.wait_for_unserved(1);
    assert_eq!(run.told(), ["failed"]);
}

#[test]
fn a_client_that_leaves_by_itself_is_not_unserved() {
    let run = start();
    for _ in 0..200 {
        let mut stream = run.raw();
        say(&mut stream, HELLO);
        drop(stream);
        drop(run.raw());
        std::thread::sleep(Duration::from_millis(3));
    }
    let mut mute = run.raw();
    hear(&mut mute);
    run.all_given_back("clients that leave");
    assert_eq!(run.unserved(), 0, "{:?}", run.told());
}
