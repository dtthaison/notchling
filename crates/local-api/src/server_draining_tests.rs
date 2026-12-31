#![cfg(target_os = "macos")]

use crate::client::{Client, ConnectOptions};
use crate::server::{Caller, Handler, Limits, OpSpec, Server, ServerConfig};
use crate::testutil::{listening, TempDir};
use crate::tier::Allowlist;
use crate::wire::{ApiError, ClientKind};
use serde_json::{json, Value};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(30);
const SOCKET_INFO: libc::c_int = 3;
const STATE_AT: usize = 192;
const DRAINING: u16 = 0x4000;
const LONG: usize = 900_000;

struct Echo;

impl Handler for Echo {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        matches!(op, "echo" | "long").then_some(OpSpec::AGENT_READ)
    }

    fn call(&self, _: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            "long" => Ok(json!("x".repeat(LONG))),
            _ => Ok(args.clone()),
        }
    }

    fn known_ops(&self) -> &[&'static str] {
        &["echo", "long"]
    }
}

fn inspect(pid: i32, descriptor: i32) -> Option<u16> {
    let mut info = [0u8; 2048];
    let size = info.len() as libc::c_int;
    let into = info.as_mut_ptr().cast();
    let got = unsafe { libc::proc_pidfdinfo(pid, descriptor, SOCKET_INFO, into, size) };
    (got > 0).then(|| u16::from_ne_bytes([info[STATE_AT], info[STATE_AT + 1]]))
}

fn draining(listener: i32) -> bool {
    inspect(std::process::id() as i32, listener).is_some_and(|state| state & DRAINING != 0)
}

fn inspect_children(listener: i32, stop: &AtomicBool) {
    let me = std::process::id() as i32;
    let mut pids = [0i32; 1024];
    while !stop.load(Ordering::SeqCst) {
        let size = std::mem::size_of_val(&pids) as libc::c_int;
        let found = unsafe { libc::proc_listchildpids(me, pids.as_mut_ptr().cast(), size) };
        let found = usize::try_from(found).unwrap_or(0).min(pids.len());
        for pid in pids.iter().take(found).filter(|pid| **pid > 0) {
            let _ = inspect(*pid, listener);
        }
    }
}

fn start_children_while_their_descriptors_are_read(listener: i32) {
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| inspect_children(listener, &stop));
        }
        let deadline = Instant::now() + WAIT;
        while !draining(listener) && Instant::now() < deadline {
            let child = Command::new("true")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn();
            let _ = child.and_then(|mut child| child.wait());
        }
        stop.store(true, Ordering::SeqCst);
    });
}

#[test]
fn a_listener_the_kernel_marked_while_a_child_started_still_serves_everyone() {
    let dir = TempDir::new("srv-drain");
    let socket = dir.path().join("run/notchlingd.sock");
    let config = ServerConfig {
        socket: socket.clone(),
        allowlist: Allowlist::empty(),
        events: None,
        version: "9.9.9".into(),
        limits: Limits {
            tick: Duration::from_millis(50),
            ..Limits::default()
        },
    };
    let server = Server::bind(config, Arc::new(Echo)).unwrap();
    let (handle, thread) = server.spawn().unwrap();
    let listener = listening(&socket).unwrap();
    assert!(!draining(listener));
    start_children_while_their_descriptors_are_read(listener);
    assert!(draining(listener), "the fault did not come up in time");

    let options = ConnectOptions {
        check_server: false,
        ..ConnectOptions::default()
    };
    let mut answers = Vec::new();
    for round in 0..5 {
        let made = Client::connect_with(&socket, ClientKind::Cli, "0.1.0", &options);
        let asked = made.and_then(|mut client| {
            client.next_event(Duration::from_millis(120))?;
            let echo = client.call("echo", json!({ "a": round }))?;
            let long = client.call("long", json!({}))?;
            Ok((echo["a"] == round, long.as_str().map(str::len)))
        });
        answers.push(asked.map_err(|e| e.to_string()));
    }
    handle.shutdown();
    let _ = thread.join();
    assert_eq!(answers, vec![Ok((true, Some(LONG))); 5]);
}
