#![cfg(unix)]

use crate::common;

use common::SpawnRetrying;
use notchling_work::bots::plan_fence::BotFence;
use serde_json::{json, Value};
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
    let dir =
        notchling_platform::files::short_temp().join(format!("nl-hb-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("root/notchling/bot-fences")).unwrap();
    std::fs::create_dir_all(dir.join("project")).unwrap();
    Dir(dir)
}

fn put_fence(dir: &Path, run: &str, expires: i64) {
    let fence = BotFence {
        session: "s-1".into(),
        run: run.into(),
        root: std::fs::canonicalize(dir.join("project"))
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        tools: ["Read", "Grep", "Glob", "Bash"].map(String::from).to_vec(),
        commands: ["git log", "rg"].map(String::from).to_vec(),
        expires,
        write: false,
    };
    std::fs::write(
        dir.join(format!("root/notchling/bot-fences/{run}.json")),
        fence.to_bytes(),
    )
    .unwrap();
}

fn far_future() -> i64 {
    i64::MAX / 2
}

fn pre(session: &str, tool: &str, input: Value) -> Vec<u8> {
    json!({"session_id": session, "hook_event_name": "PreToolUse",
        "tool_name": tool, "tool_input": input})
    .to_string()
    .into_bytes()
}

fn hook(dir: &Path, stdin: &[u8]) -> (Output, Duration) {
    hook_args(dir, &["hook", "--bot-run", "run-1"], stdin)
}

fn hook_args(dir: &Path, args: &[&str], stdin: &[u8]) -> (Output, Duration) {
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_notchling"))
        .args(args)
        .env("NOTCHLING_DATA_ROOT", dir.join("root"))
        .env("HOME", dir)
        .env_remove("CLAUDE_CONFIG_DIR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn_retrying();
    child.stdin.take().unwrap().write_all(stdin).unwrap();
    let out = child.wait_with_output().unwrap();
    (out, started.elapsed())
}

fn allowed(out: &Output) {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).expect("allow json");
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "allow");
}

fn reason(out: &Output) -> String {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).expect("deny json");
    let h = &v["hookSpecificOutput"];
    assert_eq!(h["permissionDecision"], "deny");
    h["permissionDecisionReason"].as_str().unwrap().to_string()
}

#[test]
fn a_fenced_session_is_denied_a_write_with_no_daemon() {
    let dir = scratch("write");
    put_fence(&dir.0, "run-1", far_future());
    hook_args(&dir.0, &["help"], b"");
    let (out, took) = hook(&dir.0, &pre("s-1", "Write", json!({"file_path": "x"})));
    println!("notchling hook, bot fence deny: {took:?}");
    assert!(!reason(&out).is_empty());
    assert!(took < Duration::from_secs(4));
    assert!(!dir.0.join("root/notchling/notchling.sock").exists());
}

#[test]
fn a_fenced_session_is_allowed_a_listed_call_in_its_root() {
    let dir = scratch("allow");
    put_fence(&dir.0, "run-1", far_future());
    std::fs::write(dir.0.join("project/a.txt"), "x").unwrap();
    let path = dir.0.join("project/a.txt");
    let (out, _) = hook(&dir.0, &pre("s-1", "Read", json!({"file_path": path})));
    allowed(&out);
}

#[test]
fn a_fenced_session_is_denied_a_chained_line_and_a_path_outside() {
    let dir = scratch("chain");
    put_fence(&dir.0, "run-1", far_future());
    let (out, _) = hook(&dir.0, &pre("s-1", "Bash", json!({"command": "rg a; ls"})));
    assert!(!reason(&out).is_empty());
    let (out, _) = hook(
        &dir.0,
        &pre("s-1", "Read", json!({"file_path": "/etc/hosts"})),
    );
    assert!(!reason(&out).is_empty());
}

#[test]
fn an_expired_fence_denies_everything() {
    let dir = scratch("expired");
    put_fence(&dir.0, "run-1", 1);
    let (out, _) = hook(&dir.0, &pre("s-1", "Bash", json!({"command": "rg a"})));
    assert!(!reason(&out).is_empty());
}

#[test]
fn a_bot_run_with_no_fence_file_is_denied() {
    let dir = scratch("none");
    let (out, _) = hook(&dir.0, &pre("s-1", "Write", json!({"file_path": "x"})));
    assert!(!reason(&out).is_empty());
    let (out, _) = hook(&dir.0, &pre("s-1", "Read", json!({"file_path": "a"})));
    assert!(!reason(&out).is_empty());
}

#[test]
fn a_call_with_no_bot_run_prints_nothing_even_when_a_fence_exists() {
    let dir = scratch("plain");
    put_fence(&dir.0, "run-1", far_future());
    let (out, _) = hook_args(
        &dir.0,
        &["hook"],
        &pre("s-1", "Write", json!({"file_path": "x"})),
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
}

#[test]
fn a_job_moved_to_a_new_session_id_stays_fenced() {
    let dir = scratch("moved");
    put_fence(&dir.0, "run-1", far_future());
    let (out, _) = hook(&dir.0, &pre("s-2", "Write", json!({"file_path": "x"})));
    assert!(!reason(&out).is_empty());
}

#[test]
fn a_call_a_user_rule_would_allow_or_a_wide_option_is_denied() {
    let dir = scratch("wide");
    put_fence(&dir.0, "run-1", far_future());
    for command in ["ssh host uptime", "rg -if/abs/file foo", "git log --ext"] {
        let (out, _) = hook(&dir.0, &pre("s-1", "Bash", json!({"command": command})));
        assert!(!reason(&out).is_empty(), "{command}");
    }
}

#[test]
fn bad_input_in_a_bot_run_is_denied_and_exits_zero() {
    let dir = scratch("bad");
    put_fence(&dir.0, "run-1", far_future());
    let (out, _) = hook(&dir.0, b"not json at all");
    assert!(!reason(&out).is_empty());
}

#[test]
fn bad_input_outside_a_bot_run_prints_nothing_and_exits_zero() {
    let dir = scratch("bad-plain");
    let (out, _) = hook_args(&dir.0, &["hook"], b"not json at all");
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
}
