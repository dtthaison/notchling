#![cfg(unix)]

use crate::common;

use common::tether::Tether;
use common::{fixture_root, home, scratch, Daemon, SpawnRetrying};
use notchling_local_api::{ensure_daemon_with, Client, ClientKind, SpawnOptions, Started};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HOLD: &str = "NOTCHLING_TEST_HELD_DAEMONS";
const HOLDER: &str = "tethered_daemon::holds_daemons_until_it_is_killed";

fn alive(pid: libc::pid_t) -> bool {
    unsafe { libc::kill(pid, 0) == 0 }
}

fn wait_until(wait: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + wait;
    while !done() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

#[test]
fn holds_daemons_until_it_is_killed() {
    let Some(dir) = std::env::var_os(HOLD) else {
        return;
    };
    let dir = Path::new(&dir);
    let root = fixture_root(&dir.join("shared"));
    let shared = Daemon::start(&root, &home(dir));

    let socket = dir.join("s/notchlingd.sock");
    let options = SpawnOptions {
        wait: Duration::from_secs(30),
        data_root: Some(fixture_root(&dir.join("detached"))),
    };
    let binary = Path::new(env!("CARGO_BIN_EXE_notchling"));
    assert_eq!(
        ensure_daemon_with(binary, &socket, &options).unwrap(),
        Started::Spawned
    );
    let _tether = Tether::on_daemon_at(&socket);
    let detached = Client::connect(&socket, ClientKind::Cli, "0.1.0")
        .and_then(|mut c| c.status())
        .unwrap()
        .pid;

    let made = dir.join("pids.new");
    std::fs::write(&made, format!("{} {detached}", shared.pid().unwrap())).unwrap();
    std::fs::rename(made, dir.join("pids")).unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

fn daemons_end_when_their_holder_is_killed(tag: &str, whole_group: bool) {
    let dir = scratch(tag);
    let mut holder = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", HOLDER, "--nocapture"])
        .env(HOLD, &dir.0)
        .env("HOME", home(&dir.0))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn_retrying();
    let pids = dir.0.join("pids");
    let ready = wait_until(Duration::from_secs(90), || pids.exists());

    let target = holder.id() as libc::pid_t;
    let target = if whole_group { -target } else { target };
    unsafe { libc::kill(target, libc::SIGKILL) };
    let _ = holder.wait();
    assert!(ready, "the holder never started its daemons");

    let text = std::fs::read_to_string(pids).unwrap();
    let mut left: Vec<(&str, libc::pid_t)> = ["shared", "detached"]
        .into_iter()
        .zip(text.split_whitespace().map(|pid| pid.parse().unwrap()))
        .collect();
    assert_eq!(left.len(), 2, "{text}");
    wait_until(Duration::from_secs(10), || {
        left.retain(|(_, pid)| alive(*pid));
        left.is_empty()
    });
    for (_, pid) in &left {
        unsafe { libc::kill(*pid, libc::SIGKILL) };
    }
    assert!(left.is_empty(), "daemons outlived their test: {left:?}");
}

#[test]
fn a_killed_test_takes_its_daemons_with_it() {
    daemons_end_when_their_holder_is_killed("tether-one", false);
}

#[test]
fn a_test_killed_with_its_group_takes_its_daemons_with_it() {
    daemons_end_when_their_holder_is_killed("tether-group", true);
}
