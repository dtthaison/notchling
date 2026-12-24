#![cfg(target_os = "macos")]

use crate::client::{Client, ConnectOptions};
use crate::server::{Caller, Handler, Limits, OpSpec, Server, ServerConfig, ServerHandle};
use crate::testutil::{field_text, TempDir};
use crate::tier::Allowlist;
use crate::wire::{ApiError, ClientKind};
use notchling_events::MemorySink;
use serde_json::Value;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

const CHILD: &str = "NL_SERVER_LIMITS_CHILD";
const HELLO: &[u8] =
    b"{\"id\":1,\"op\":\"hello\",\"args\":{\"client\":\"cli\",\"version\":\"0.1.0\",\"api\":1}}\n";
const MIB: u64 = 1 << 20;
const NO_THREAD_FITS: u64 = MIB;
const ONE_THREAD_FITS: u64 = 3 * MIB;

struct Nothing;

impl Handler for Nothing {
    fn spec(&self, _: &str) -> Option<OpSpec> {
        None
    }

    fn call(&self, _: &Caller, _: &str, _: &Value) -> Result<Value, ApiError> {
        Ok(Value::Null)
    }
}

fn in_a_child(test: &str) {
    let out = Command::new("/usr/bin/perl")
        .args(["-e", "alarm shift; exec @ARGV", "60"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

fn start(dir: &TempDir) -> (PathBuf, ServerHandle, Arc<MemorySink>) {
    let socket = dir.path().join("run/notchlingd.sock");
    let sink = Arc::new(MemorySink::new());
    let server = Server::bind(
        ServerConfig {
            socket: socket.clone(),
            allowlist: Allowlist::empty(),
            events: Some(sink.clone()),
            version: "9.9.9".into(),
            limits: Limits::default(),
        },
        Arc::new(Nothing),
    )
    .unwrap();
    let (handle, _thread) = server.spawn().unwrap();
    (socket, handle, sink)
}

fn connect(socket: &Path) -> Client {
    let options = ConnectOptions {
        check_server: false,
        ..ConnectOptions::default()
    };
    Client::connect_with(socket, ClientKind::Cli, "0.1.0", &options).unwrap()
}

fn answer(socket: &Path, wait: Duration) -> (bool, Duration) {
    let mut stream = UnixStream::connect(socket).unwrap();
    let _ = stream.set_read_timeout(Some(wait));
    let asked = Instant::now();
    let _ = stream.write_all(HELLO);
    let mut some = [0u8; 64];
    let heard = matches!(stream.read(&mut some), Ok(n) if n > 0);
    (heard, asked.elapsed())
}

fn told(sink: &MemorySink) -> Vec<String> {
    sink.events()
        .iter()
        .filter(|event| event.spec.name == "api.unserved")
        .filter_map(|event| field_text(event, "why"))
        .collect()
}

fn limit(resource: i32, to: u64) -> bool {
    let mut now = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    assert_eq!(unsafe { libc::getrlimit(resource, &mut now) }, 0);
    now.rlim_cur = to.min(now.rlim_max);
    unsafe { libc::setrlimit(resource, &now) == 0 }
}

fn address_space_in_use() -> u64 {
    let (mut low, mut high) = (0u64, 1u64 << 46);
    while high - low > MIB / 4 {
        let middle = low + (high - low) / 2;
        if limit(libc::RLIMIT_AS, middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
    high
}

#[test]
fn without_room_for_a_thread_the_daemon_closes_at_once_says_why_and_comes_back() {
    if !is_child() {
        return in_a_child(
            "server_limits_tests::without_room_for_a_thread_the_daemon_closes_at_once_says_why_and_comes_back",
        );
    }
    let dir = TempDir::new("srv-as");
    let (socket, handle, sink) = start(&dir);
    let mut before = connect(&socket);
    before.status().unwrap();
    let used = address_space_in_use();
    for room in [NO_THREAD_FITS, ONE_THREAD_FITS] {
        assert!(limit(libc::RLIMIT_AS, used + room));
        for _ in 0..5 {
            let (heard, took) = answer(&socket, Duration::from_secs(3));
            assert!(!heard && took < Duration::from_secs(1), "{heard} {took:?}");
        }
    }
    let seats = before.status().expect("the held client is still served");
    assert_eq!(seats.connections.unwrap().open, 1);
    assert!(limit(libc::RLIMIT_AS, libc::RLIM_INFINITY));
    assert_eq!(told(&sink), ["no_thread"]);
    assert_eq!(handle.status().connections.unwrap().unserved, 10);
    assert!(answer(&socket, Duration::from_secs(3)).0);
}

#[test]
fn without_a_free_descriptor_macos_drops_the_client_and_it_is_told() {
    if !is_child() {
        return in_a_child(
            "server_limits_tests::without_a_free_descriptor_macos_drops_the_client_and_it_is_told",
        );
    }
    let dir = TempDir::new("srv-nofile");
    let (socket, handle, sink) = start(&dir);
    assert!(limit(libc::RLIMIT_NOFILE, 64));
    let mut hoard: Vec<std::fs::File> = Vec::new();
    while let Ok(file) = std::fs::File::open("/dev/null") {
        hoard.push(file);
    }
    for _ in 0..3 {
        hoard.pop();
        let (heard, took) = answer(&socket, Duration::from_secs(3));
        assert!(!heard && took < Duration::from_secs(1), "{heard} {took:?}");
        hoard.push(std::fs::File::open("/dev/null").unwrap());
    }
    drop(hoard);
    assert_eq!(told(&sink), ["no_descriptor"]);
    assert_eq!(handle.status().connections.unwrap().unserved, 3);
    assert!(answer(&socket, Duration::from_secs(3)).0);
}
