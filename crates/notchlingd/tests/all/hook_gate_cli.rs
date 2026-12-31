#![cfg(unix)]

use crate::common;

use common::SpawnRetrying;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

struct Dir(pub PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Dir {
    let dir = notchling_platform::files::short_temp()
        .join(format!("nl-hgate-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("root").join("notchling")).unwrap();
    Dir(dir)
}

fn fixture(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("hook")
        .join(name);
    std::fs::read(path).unwrap()
}

fn gate_hook(dir: &Path, stdin: &[u8]) -> (Output, Duration) {
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_notchling"))
        .args(["hook", "--gate"])
        .env("NOTCHLING_DATA_ROOT", dir.join("root"))
        .env("HOME", dir)
        .env("CLAUDE_CONFIG_DIR", dir.join("claude"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn_retrying();
    let _ = child.stdin.take().unwrap().write_all(stdin);
    let out = child.wait_with_output().unwrap();
    (out, started.elapsed())
}

fn passed(out: &Output) -> bool {
    out.status.code() == Some(0) && out.stdout.is_empty()
}

#[test]
fn with_no_daemon_every_stop_passes_at_once() {
    let dir = scratch("none");
    for name in ["stop.json", "stop-after-block.json"] {
        let (out, took) = gate_hook(&dir.0, &fixture(name));
        assert!(passed(&out), "{name}: {out:?}");
        assert!(took < Duration::from_secs(5), "{name}: {took:?}");
    }
}

#[test]
fn bad_input_and_other_events_pass() {
    let dir = scratch("bad");
    for input in [
        b"".to_vec(),
        b"not json".to_vec(),
        fixture("permission-request.json"),
    ] {
        let (out, took) = gate_hook(&dir.0, &input);
        assert!(passed(&out), "{out:?}");
        assert!(took < Duration::from_secs(5), "{took:?}");
    }
}

#[test]
fn extra_arguments_still_pass() {
    let dir = scratch("args");
    let mut child = Command::new(env!("CARGO_BIN_EXE_notchling"))
        .args(["hook", "--gate", "--unknown"])
        .env("NOTCHLING_DATA_ROOT", dir.0.join("root"))
        .env("HOME", &dir.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn_retrying();
    let _ = child.stdin.take().unwrap().write_all(&fixture("stop.json"));
    let out = child.wait_with_output().unwrap();
    assert!(passed(&out), "{out:?}");
}
