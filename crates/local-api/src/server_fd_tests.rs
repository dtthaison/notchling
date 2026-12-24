#![cfg(unix)]

use crate::client::{Client, ConnectOptions};
use crate::server::{Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle};
use crate::testutil::TempDir;
use crate::tier::Allowlist;
use crate::wire::{ApiError, ClientKind};
use serde_json::{json, Value};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(5);

struct Waits;

impl Handler for Waits {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            "echo" | "test.wait" => Some(OpSpec::AGENT_READ),
            _ => None,
        }
    }

    fn call(&self, _: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        if op == "test.wait" {
            let ms = args.get("ms").and_then(Value::as_u64).unwrap_or(5_000);
            let until = Instant::now() + Duration::from_millis(ms);
            while crate::caller_still_there() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        Ok(args.clone())
    }

    fn topics(&self) -> &[&str] {
        &["sessions"]
    }

    fn known_ops(&self) -> &[&'static str] {
        &["echo", "test.wait"]
    }
}

struct Running {
    _dir: TempDir,
    socket: PathBuf,
    handle: ServerHandle,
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

fn start(idle: Duration) -> Running {
    let dir = TempDir::new("srv-fd");
    let socket = dir.path().join("run/notchlingd.sock");
    let server = Server::bind(
        ServerConfig {
            socket: socket.clone(),
            allowlist: Allowlist::empty(),
            events: None,
            version: "9.9.9".into(),
            limits: Limits {
                max_clients: 32,
                app_reserved: 0,
                hello_within: Duration::from_millis(600),
                idle_within: idle,
                line_within: Duration::from_millis(600),
                write_within: Duration::from_millis(500),
                queue: 8,
                tick: Duration::from_millis(50),
                ..Limits::default()
            },
        },
        Arc::new(Waits),
    )
    .unwrap();
    let (handle, thread) = server.spawn().unwrap();
    Running {
        _dir: dir,
        socket,
        handle,
        thread: Some(thread),
    }
}

fn connect(socket: &Path, kind: ClientKind) -> Client {
    let options = ConnectOptions {
        check_server: false,
        ..ConnectOptions::default()
    };
    Client::connect_with(socket, kind, "0.1.0", &options).unwrap()
}

fn bound_to(fd: i32, want: &[u8]) -> bool {
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
    let got = unsafe { libc::getsockname(fd, std::ptr::addr_of_mut!(addr).cast(), &mut len) };
    if got != 0 || i32::from(addr.sun_family) != libc::AF_UNIX {
        return false;
    }
    let path: Vec<u8> = addr
        .sun_path
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| c.to_ne_bytes()[0])
        .collect();
    path == want
}

fn server_side(socket: &Path) -> usize {
    let want = socket.as_os_str().as_bytes();
    let top = unsafe { libc::getdtablesize() }.clamp(0, 1 << 16);
    (0..top).filter(|fd| bound_to(*fd, want)).count()
}

fn settles_at(run: &Running, want: usize) -> usize {
    let deadline = Instant::now() + WAIT;
    loop {
        let now = server_side(&run.socket);
        if now == want || Instant::now() >= deadline {
            return now;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

const HELLO: &[u8] = br#"{"id":1,"op":"hello","args":{"client":"hook","version":"0.1.0","api":1}}"#;

#[test]
fn each_client_holds_one_descriptor_in_the_server() {
    let run = start(WAIT);
    assert_eq!(settles_at(&run, 1), 1, "the listener alone");
    let mut held: Vec<Client> = (0..6)
        .map(|_| connect(&run.socket, ClientKind::Cli))
        .collect();
    for client in &mut held {
        client.status().unwrap();
    }
    assert_eq!(settles_at(&run, 7), 7, "one descriptor per client");
    drop(held);
    assert_eq!(settles_at(&run, 1), 1);
    assert_eq!(run.handle.connections(), 0);
}

#[test]
fn a_client_that_goes_away_leaves_no_descriptor_open() {
    let run = start(WAIT);
    let mut ended = connect(&run.socket, ClientKind::Cli);
    ended.status().unwrap();
    drop(ended);

    let mut cut = UnixStream::connect(&run.socket).unwrap();
    cut.write_all(HELLO).unwrap();
    cut.write_all(b"\n{\"id\":2,\"op\":\"ec").unwrap();
    drop(cut);

    let mut unread = UnixStream::connect(&run.socket).unwrap();
    unread
        .set_write_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    unread.write_all(HELLO).unwrap();
    unread.write_all(b"\n").unwrap();
    let pad = "x".repeat(2000);
    for id in 2..40 {
        let line = format!("{{\"id\":{id},\"op\":\"echo\",\"args\":{{\"pad\":\"{pad}\"}}}}\n");
        if unread.write_all(line.as_bytes()).is_err() {
            break;
        }
    }
    drop(unread);

    let silent = UnixStream::connect(&run.socket).unwrap();

    let mut hook = connect(&run.socket, ClientKind::Hook);
    hook.set_timeout(Duration::from_millis(200));
    assert!(
        hook.call("test.wait", json!({})).is_err(),
        "the hook gave up"
    );
    drop(hook);

    assert_eq!(settles_at(&run, 1), 1, "only the listener");
    assert_eq!(run.handle.connections(), 0);
    drop(silent);
}

#[test]
fn a_hook_that_stays_connected_and_idle_is_closed_and_a_follower_stays() {
    let run = start(Duration::from_millis(400));
    let mut hook = UnixStream::connect(&run.socket).unwrap();
    hook.write_all(HELLO).unwrap();
    hook.write_all(b"\n").unwrap();
    let mut follower = connect(&run.socket, ClientKind::Cli);
    follower.subscribe(&["sessions"]).unwrap();
    assert_eq!(
        settles_at(&run, 2),
        2,
        "the hook is closed, the follower is not"
    );
    assert!(follower.status().is_ok());
    drop(hook);
}

#[test]
fn a_call_longer_than_the_idle_deadline_does_not_close_the_client_after_it() {
    let run = start(Duration::from_millis(400));
    let mut client = connect(&run.socket, ClientKind::Cli);
    assert_eq!(
        client.call("test.wait", json!({"ms": 700})).unwrap(),
        json!({"ms": 700})
    );
    std::thread::sleep(Duration::from_millis(100));
    assert!(client.status().is_ok(), "the next call on the same client");
}
