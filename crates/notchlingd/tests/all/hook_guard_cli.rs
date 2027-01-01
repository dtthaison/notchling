#![cfg(unix)]

use crate::common;

use common::SpawnRetrying;
use serde_json::{json, Value};
use std::io::Write;
use std::os::fd::AsRawFd;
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
        notchling_platform::files::short_temp().join(format!("nl-hg-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("root/notchling/guard")).unwrap();
    Dir(dir)
}

fn guard_hook(dir: &Path, stdin: &[u8]) -> (Output, Duration) {
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_notchling"))
        .args(["hook", "--guard"])
        .env("NOTCHLING_DATA_ROOT", dir.join("root"))
        .env("HOME", dir)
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

fn event(command: &str) -> Vec<u8> {
    json!({"session_id": "s1", "hook_event_name": "PreToolUse", "tool_name": "Bash",
        "tool_use_id": "toolu_1", "cwd": "/work", "tool_input": {"command": command}})
    .to_string()
    .into_bytes()
}

fn fable_judge(kind: &str) -> Vec<u8> {
    json!({
        "session_id": "s1",
        "hook_event_name": "PreToolUse",
        "tool_name": "Agent",
        "tool_use_id": "toolu_1",
        "tool_input": {"description": "[judge] pick a design", "model": "fable", "subagent_type": kind}
    })
    .to_string()
    .into_bytes()
}

fn policy(dir: &Path, level: &str) {
    std::fs::write(
        dir.join("root/notchling/guard/policy.json"),
        json!({"v": 1, "level": level, "cap": 5}).to_string(),
    )
    .unwrap();
}

fn queue(dir: &Path) -> String {
    let mut paths: Vec<_> = std::fs::read_dir(dir.join("root/notchling/guard/spool"))
        .map(|e| e.flatten().map(|e| e.path()).collect::<Vec<_>>())
        .unwrap_or_default();
    paths.sort();
    paths
        .iter()
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .collect()
}

#[test]
fn with_no_policy_the_hook_prints_nothing_and_records_nothing() {
    let dir = scratch("none");
    let (out, took) = guard_hook(&dir.0, &event("sleep 60"));
    assert!(passed(&out));
    assert!(took < Duration::from_secs(10));
    assert_eq!(queue(&dir.0), "");
}

#[test]
fn with_a_log_only_policy_the_hook_prints_nothing_and_queues_a_row() {
    let dir = scratch("log");
    policy(&dir.0, "log");
    let (out, _) = guard_hook(&dir.0, &fable_judge("general-purpose"));
    assert!(passed(&out));
    let text = queue(&dir.0);
    assert!(!text.contains("pick a design"));
    let row: Value = serde_json::from_str(text.trim()).unwrap();
    assert_eq!(row["rule"], "model");
    assert_eq!(row["action"], "block");
    assert_eq!(row["session"], "s1");
}

#[test]
fn block_level_denies_a_fable_judge_with_one_reason() {
    let dir = scratch("block");
    policy(&dir.0, "block");
    let (out, _) = guard_hook(&dir.0, &fable_judge("general-purpose"));
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        reply,
        json!({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": "Fable is for [hardest] work only: use opus for [judge], or put the reason in the tag, like [judge up: two fixes failed]."
        }})
    );
    let row: Value = serde_json::from_str(queue(&dir.0).trim()).unwrap();
    assert_eq!(row["action"], "block");
}

#[test]
fn block_level_records_corrections_without_output() {
    let dir = scratch("correct");
    policy(&dir.0, "block");
    let (out, _) = guard_hook(&dir.0, &fable_judge("notchling-builder"));
    assert!(passed(&out));
    let row: Value = serde_json::from_str(queue(&dir.0).trim()).unwrap();
    assert_eq!(row["action"], "correct");
}

#[test]
fn an_unknown_policy_level_passes_even_for_a_fable_judge() {
    let dir = scratch("bad-policy");
    policy(&dir.0, "unknown");
    let (out, _) = guard_hook(&dir.0, &fable_judge("general-purpose"));
    assert!(passed(&out));
    assert!(queue(&dir.0).is_empty());
}

#[test]
fn block_level_passes_if_the_session_lock_is_held() {
    let dir = scratch("locked");
    policy(&dir.0, "block");
    let sessions = dir.0.join("root/notchling/guard/sessions");
    std::fs::create_dir(&sessions).unwrap();
    let lock = std::fs::File::create(sessions.join("s1.lock")).unwrap();
    assert_eq!(
        unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) },
        0
    );
    let (out, _) = guard_hook(&dir.0, &fable_judge("general-purpose"));
    assert!(passed(&out));
    assert!(queue(&dir.0).is_empty());
}

#[test]
fn block_level_passes_if_the_spool_is_unusable() {
    let dir = scratch("no-spool");
    policy(&dir.0, "block");
    std::fs::write(dir.0.join("root/notchling/guard/spool"), "x").unwrap();
    let (out, _) = guard_hook(&dir.0, &fable_judge("general-purpose"));
    assert!(passed(&out));
}

#[test]
fn garbage_empty_and_huge_input_all_pass() {
    let dir = scratch("junk");
    policy(&dir.0, "block");
    for stdin in [
        Vec::new(),
        b"{".to_vec(),
        b"\xff\xfe\x00".to_vec(),
        vec![b'x'; 3 * 1024 * 1024],
    ] {
        let (out, took) = guard_hook(&dir.0, &stdin);
        assert!(passed(&out));
        assert!(took < Duration::from_secs(10));
    }
    assert_eq!(queue(&dir.0), "");
}

#[test]
fn an_unknown_guard_flag_still_passes() {
    let dir = scratch("flag");
    let out = Command::new(env!("CARGO_BIN_EXE_notchling"))
        .args(["hook", "--guard", "--bogus"])
        .env("NOTCHLING_DATA_ROOT", dir.0.join("root"))
        .env("HOME", &dir.0)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(passed(&out));
}
