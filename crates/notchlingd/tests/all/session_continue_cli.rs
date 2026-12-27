#![cfg(unix)]

use crate::common::{self, SpawnRetrying};
use notchling_local_api::{
    ops, Allowlist, ApiError, Caller, Handler, Limits, OpSpec, Server, ServerConfig,
};
use serde_json::{json, Value};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SOCKET_ENV: &str = "NL_CONTINUE_DAEMON_SOCKET";
const CASE_ENV: &str = "NL_CONTINUE_DAEMON_CASE";

struct FreeContinue {
    case: String,
}

impl Handler for FreeContinue {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == ops::SESSION_CONTINUE).then_some(OpSpec::AGENT_ACTS)
    }

    fn call(&self, _: &Caller, _: &str, _: &Value) -> Result<Value, ApiError> {
        let result = match self.case.as_str() {
            "resumed" => json!({"jobId": null}),
            case => json!({"jobId": "new1", "continuedFrom": "codex:old", "handoff": true,
                "messageQueued": case != "lost"}),
        };
        Ok(json!({"free": true, "action": "continue", "session": "codex:old", "result": result}))
    }
}

#[test]
fn the_fake_daemon_this_test_starts() {
    let Some(socket) = std::env::var_os(SOCKET_ENV).map(PathBuf::from) else {
        return;
    };
    let config = ServerConfig {
        socket,
        allowlist: Allowlist::empty(),
        events: None,
        version: "9.9.9".into(),
        limits: Limits::default(),
    };
    let handler = FreeContinue {
        case: std::env::var(CASE_ENV).unwrap_or_default(),
    };
    Server::bind(config, Arc::new(handler))
        .unwrap()
        .run()
        .unwrap();
}

fn continued(tag: &str, case: &str, extra: &[&str]) -> (i32, String, String) {
    let dir = common::scratch(tag);
    let socket = common::socket(&dir.0);
    std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
    let mut daemon = Command::new(common::fake_daemon());
    daemon
        .args([
            "--exact",
            "session_continue_cli::the_fake_daemon_this_test_starts",
        ])
        .env(SOCKET_ENV, &socket)
        .env(CASE_ENV, case)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut daemon = daemon.spawn_daemon();
    let end = Instant::now() + Duration::from_secs(30);
    while UnixStream::connect(&socket).is_err() {
        assert!(Instant::now() < end, "the fake daemon never answered");
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = Command::new(env!("CARGO_BIN_EXE_notchling"))
        .args(["session", "continue", "codex:old", "--tool", "claude"])
        .args(extra)
        .arg("--socket")
        .arg(&socket)
        .env("NOTCHLING_DATA_ROOT", &dir.0)
        .env("HOME", &dir.0)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let _ = daemon.kill();
    let _ = daemon.wait();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn a_free_continue_names_the_new_session() {
    let (code, out, err) = continued("cont-ok", "queued", &[]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(out, "Continued the session new1.\n");
}

#[test]
fn a_free_continue_without_a_new_id_names_the_session_it_was_asked_about() {
    let (code, out, err) = continued("cont-resumed", "resumed", &[]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(out, "Continued the session codex:old.\n");
}

#[test]
fn a_free_continue_that_lost_the_handoff_fails_and_names_the_new_session() {
    let (code, out, err) = continued("cont-lost", "lost", &[]);
    assert_eq!(code, 1, "{out}{err}");
    assert_eq!(out, "");
    assert!(err.contains("wasn't delivered"), "{err}");
    assert!(err.contains("notchling session reply new1 "), "{err}");

    let (code, out, err) = continued("cont-lost-json", "lost", &["--json"]);
    assert_eq!(code, 1, "{out}{err}");
    let told: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(told["error"]["request"]["result"]["jobId"], "new1", "{out}");
    assert_eq!(told["error"]["op"], ops::SESSION_CONTINUE, "{out}");
}
