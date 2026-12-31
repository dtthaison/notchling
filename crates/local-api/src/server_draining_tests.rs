#![cfg(target_os = "macos")]

use crate::client::{Client, ConnectOptions};
use crate::server::{Caller, Handler, Limits, OpSpec, Server, ServerConfig};
use crate::testutil::{listening, TempDir};
use crate::tier::Allowlist;
use crate::wire::{ApiError, ClientKind};
use notchling_platform::draining::{drain, is_draining};
use serde_json::{json, Value};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::Arc;
use std::time::Duration;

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

#[test]
fn a_connection_whose_client_left_is_not_taken_for_the_listener() {
    let dir = TempDir::new("srv-listening");
    let socket = dir.path().join("a.sock");
    let bound = UnixListener::bind(&socket).unwrap();
    let client = UnixStream::connect(&socket).unwrap();
    let (left, _) = bound.accept().unwrap();
    drop(client);
    let above = left.as_raw_fd() + 1;
    let moved = unsafe { libc::fcntl(bound.as_raw_fd(), libc::F_DUPFD_CLOEXEC, above) };
    assert!(moved >= above, "the listener has the higher number");
    let moved = unsafe { OwnedFd::from_raw_fd(moved) };
    drop(bound);
    assert_eq!(listening(&socket), Some(moved.as_raw_fd()));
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
    assert!(!is_draining(listener));
    assert!(drain(listener), "the fault did not come up in time");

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
