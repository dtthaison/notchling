#![cfg(unix)]

use crate::client::{Client, ConnectOptions};
use crate::own::Own;
use crate::server::{Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle};
use crate::testutil::{accepted, field_text, TempDir};
use crate::tier::Allowlist;
use crate::transport::Stream;
use crate::wire::{ApiError, ClientKind};
use notchling_events::field::FieldValue;
use notchling_events::MemorySink;
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const CHILD: &str = "NL_LOST_DESCRIPTOR_CHILD";
const WAIT: Duration = Duration::from_secs(10);
const HELLO: &[u8] =
    b"{\"id\":1,\"op\":\"hello\",\"args\":{\"client\":\"cli\",\"version\":\"0.1.0\",\"api\":1}}\n";

fn in_its_own_process(test: &str) -> bool {
    if std::env::var_os(CHILD).is_some() {
        return false;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("server_lost_tests::{test}")])
        .args(["--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.is_some_and(|s| s.success()), "{test}: {status:?}");
    true
}

#[derive(Default)]
struct Busy {
    entered: AtomicBool,
    let_go: AtomicBool,
}

impl Handler for Busy {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        matches!(op, "echo" | "busy").then_some(OpSpec::AGENT_READ)
    }

    fn call(&self, _: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        if op == "busy" {
            self.entered.store(true, Ordering::SeqCst);
            until("the test lets go", || self.let_go.load(Ordering::SeqCst));
        }
        Ok(args.clone())
    }

    fn known_ops(&self) -> &[&'static str] {
        &["echo", "busy"]
    }
}

struct Running {
    dir: TempDir,
    socket: PathBuf,
    handler: Arc<Busy>,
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
    let dir = TempDir::new("srv-lost");
    let socket = dir.path().join("run/notchlingd.sock");
    let sink = Arc::new(MemorySink::new());
    let handler = Arc::new(Busy::default());
    let config = ServerConfig {
        socket: socket.clone(),
        allowlist: Allowlist::empty(),
        events: Some(sink.clone()),
        version: "9.9.9".into(),
        limits: Limits {
            tick: Duration::from_millis(50),
            ..Limits::default()
        },
    };
    let server = Server::bind(config, handler.clone()).unwrap();
    let (handle, thread) = server.spawn().unwrap();
    Running {
        dir,
        socket,
        handler,
        handle,
        sink,
        thread: Some(thread),
    }
}

fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "waited for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Running {
    fn greeted(&self) -> UnixStream {
        let mut stream = UnixStream::connect(&self.socket).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        stream.write_all(HELLO).unwrap();
        let mut some = [0u8; 256];
        assert!(stream.read(&mut some).unwrap() > 0);
        stream
    }

    fn only_descriptor(&self) -> i32 {
        let open = accepted(&self.socket);
        assert_eq!(open.len(), 1, "{open:?}");
        open[0]
    }

    fn unserved(&self) -> u64 {
        self.handle.status().connections.unwrap().unserved
    }

    fn lost(&self) -> Vec<notchling_events::Event> {
        let events = self.sink.events();
        events
            .into_iter()
            .filter(|event| event.spec.name == "api.descriptor_lost")
            .collect()
    }

    fn told(&self) -> Vec<String> {
        let events = self.sink.events();
        events
            .iter()
            .filter(|event| event.spec.name == "api.unserved")
            .filter_map(|event| field_text(event, "why"))
            .collect()
    }

    fn mine(&self) -> File {
        File::create(self.dir.path().join("mine")).unwrap()
    }
}

fn still_open(number: i32, file: &std::fs::Metadata) -> bool {
    let mut info: libc::stat = unsafe { std::mem::zeroed() };
    let got = unsafe { libc::fstat(number, &mut info) };
    got == 0 && info.st_ino == file.ino()
}

fn close_behind(number: i32) {
    assert_eq!(unsafe { libc::close(number) }, 0);
}

fn numbers(runs: &str) -> Vec<i32> {
    let of = |text: &str| text.parse::<i32>().unwrap();
    runs.split(',')
        .flat_map(|run| match run.split_once('-') {
            Some((first, last)) => of(first)..=of(last),
            None => of(run)..=of(run),
        })
        .collect()
}

fn counts(event: &notchling_events::Event, field: &str) -> Vec<u64> {
    let one = |value: &FieldValue| match value {
        FieldValue::UInt(n) => Some(*n),
        _ => None,
    };
    match event.fields.get(field) {
        Some(FieldValue::List(list)) => list.iter().filter_map(one).collect(),
        Some(value) => one(value).into_iter().collect(),
        None => Vec::new(),
    }
}

#[test]
fn a_socket_closed_behind_the_server_is_told_with_what_is_known() {
    if in_its_own_process("a_socket_closed_behind_the_server_is_told_with_what_is_known") {
        return;
    }
    let run = start();
    let first = run.greeted();
    let number = run.only_descriptor();
    close_behind(number);
    until("the connection ends", || run.handle.connections() == 0);
    until("it is counted", || run.unserved() == 1);
    assert_eq!(run.told(), ["socket_error"]);
    until("it is traced", || run.lost().len() == 1);
    let event = &run.lost()[0];
    assert_eq!(counts(event, "descriptor"), [number as u64]);
    assert_eq!(counts(event, "os_error"), [libc::EBADF as u64]);
    assert!(counts(event, "open")[0] >= 4);
    let free = numbers(&field_text(event, "free").unwrap());
    assert!(free.contains(&number), "{free:?}");
    assert!(free.iter().all(|n| *n < 64), "{free:?}");
    let threads = field_text(event, "threads").unwrap();
    assert!(threads.contains("notchling-api"), "{threads}");
    assert!(!run.handle.serves_nobody(), "one may be a slip");
    drop(first);

    let second = run.greeted();
    close_behind(run.only_descriptor());
    until("two within ten seconds end it", || {
        run.handle.serves_nobody()
    });
    assert_eq!(run.unserved(), 2);
    assert_eq!(run.lost().len(), 1, "at most one trace a minute");
    drop(second);
}

#[test]
fn a_number_that_went_to_someone_else_is_left_alone() {
    if in_its_own_process("a_number_that_went_to_someone_else_is_left_alone") {
        return;
    }
    let run = start();
    let mut stream = run.greeted();
    let number = run.only_descriptor();
    stream
        .write_all(b"{\"id\":2,\"op\":\"busy\",\"args\":{}}\n")
        .unwrap();
    until("the handler runs", || {
        run.handler.entered.load(Ordering::SeqCst)
    });
    close_behind(number);
    let file = run.mine();
    let own = file.metadata().unwrap();
    assert_eq!(file.as_raw_fd(), number, "the lowest free number is reused");
    run.handler.let_go.store(true, Ordering::SeqCst);
    until("the connection ends", || run.handle.connections() == 0);
    until("its slot is back", || {
        run.handle.status().connections.unwrap().open == 0
    });
    assert!(still_open(number, &own), "the server closed a file of ours");
    assert_eq!(own.len(), 0);
    assert_eq!(file.metadata().unwrap().len(), 0, "nor wrote into it");
    assert_eq!(run.unserved(), 1);
    assert_eq!(run.lost().len(), 1);
}

#[test]
fn a_reply_never_goes_to_the_client_that_got_its_number() {
    if in_its_own_process("a_reply_never_goes_to_the_client_that_got_its_number") {
        return;
    }
    let run = start();
    let mut first = run.greeted();
    let number = run.only_descriptor();
    let mut second = run.greeted();
    let other = accepted(&run.socket).into_iter().find(|n| *n != number);
    first
        .write_all(b"{\"id\":2,\"op\":\"busy\",\"args\":{\"for\":\"first\"}}\n")
        .unwrap();
    until("the handler runs", || {
        run.handler.entered.load(Ordering::SeqCst)
    });
    assert_eq!(unsafe { libc::dup2(other.unwrap(), number) }, number);
    run.handler.let_go.store(true, Ordering::SeqCst);
    until("the first connection ends", || {
        run.handle.connections() == 1
    });
    second
        .write_all(b"{\"id\":7,\"op\":\"echo\",\"args\":{\"for\":\"second\"}}\n")
        .unwrap();
    let mut some = [0u8; 256];
    let got = second.read(&mut some).unwrap();
    let said = String::from_utf8_lossy(&some[..got]).into_owned();
    assert_eq!(said, "{\"id\":7,\"ok\":{\"for\":\"second\"}}\n");
    assert_eq!(run.unserved(), 1);
}

#[test]
fn a_lost_descriptor_is_still_told_after_an_ordinary_error() {
    let run = start();
    let ordinary = std::io::Error::from_raw_os_error(libc::EPIPE);
    let gone = std::io::Error::from_raw_os_error(libc::EBADF);
    let connection = || {
        let (stream, there) = Stream::pair().unwrap();
        (Own::new(stream, run.handle.shared.clone()), there)
    };
    let (first, _there) = connection();
    first.failed(&ordinary);
    assert_eq!((run.unserved(), run.lost().len()), (1, 0));
    first.failed(&gone);
    first.failed(&gone);
    assert_eq!((run.unserved(), run.lost().len()), (1, 1), "once each");
    assert!(!run.handle.serves_nobody(), "one may be a slip");
    let (second, _there) = connection();
    second.failed(&ordinary);
    second.failed(&gone);
    assert!(run.handle.serves_nobody(), "two within ten seconds end it");
}

#[test]
fn a_client_that_leaves_in_every_way_never_reads_as_a_lost_descriptor() {
    let run = start();
    for round in 0..60 {
        let mut stream = UnixStream::connect(&run.socket).unwrap();
        match round % 4 {
            0 => {}
            1 => stream.write_all(HELLO).unwrap(),
            2 => drop(run.greeted()),
            _ => stream.shutdown(std::net::Shutdown::Both).unwrap(),
        }
    }
    let options = ConnectOptions {
        check_server: false,
        ..ConnectOptions::default()
    };
    let mut client = Client::connect_with(&run.socket, ClientKind::Cli, "0.1.0", &options).unwrap();
    assert_eq!(client.call("echo", json!({"a": 1})).unwrap()["a"], 1);
    drop(client);
    until("all are gone", || run.handle.connections() == 0);
    assert_eq!((run.unserved(), run.lost().len()), (0, 0));
    assert!(!run.handle.serves_nobody());
}
