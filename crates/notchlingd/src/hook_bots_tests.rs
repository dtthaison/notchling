use super::{answer_with, deny_value, fence_path, real_resolve, Resolve, TOO_SLOW};
use notchling_engine::bots::plan_fence::{BotFence, BAD_INPUT, EXPIRED, NOT_LISTED, OUTSIDE};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const NOW: i64 = 5_000;
const BUDGET: Duration = Duration::from_secs(3);

struct Scratch {
    base: PathBuf,
    data: PathBuf,
    root: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Scratch {
        let base = std::env::temp_dir().join(format!("nl-hb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let root = base.join("root");
        std::fs::create_dir_all(data.join("bot-fences")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "x").unwrap();
        let root = std::fs::canonicalize(root).unwrap();
        Scratch { base, data, root }
    }

    fn fence(&self, session: &str, expires: i64) -> BotFence {
        BotFence {
            session: session.into(),
            run: "run-1".into(),
            root: self.root.to_string_lossy().into_owned(),
            tools: ["Read", "Grep", "Glob", "Bash"].map(String::from).to_vec(),
            commands: ["git log", "rg", "notchling work report"]
                .map(String::from)
                .to_vec(),
            expires,
        }
    }

    fn put(&self, fence: &BotFence) {
        let path = fence_path(&self.data, &fence.session).unwrap();
        std::fs::write(path, fence.to_bytes()).unwrap();
    }

    fn ask(&self, event: &Value) -> Option<Option<Value>> {
        answer_with(event, &self.data, NOW, real_resolve(), BUDGET)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

fn pre(session: &str, tool: &str, input: Value) -> Value {
    json!({"session_id": session, "hook_event_name": "PreToolUse",
        "tool_name": tool, "tool_input": input})
}

fn reason(out: Option<Option<Value>>) -> String {
    let value = out.unwrap().unwrap();
    assert_eq!(value["hookSpecificOutput"]["permissionDecision"], "deny");
    value["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn a_session_with_no_fence_is_left_to_the_hook_as_today() {
    let s = Scratch::new("none");
    assert!(s.ask(&pre("free-1", "Write", json!({}))).is_none());
    assert!(s
        .ask(&pre("free-1", "Bash", json!({"command": "ls"})))
        .is_none());
}

#[test]
fn events_that_are_not_pre_tool_use_pass_by_even_for_a_fenced_session() {
    let s = Scratch::new("kinds");
    s.put(&s.fence("s-1", NOW + 1_000));
    for name in ["PermissionRequest", "Stop", "PostToolUse", "Notification"] {
        let event = json!({"session_id": "s-1", "hook_event_name": name, "tool_name": "Write"});
        assert!(s.ask(&event).is_none(), "{name}");
    }
    assert!(s.ask(&json!({"session_id": "s-1"})).is_none());
}

#[test]
fn a_fenced_session_is_allowed_a_listed_call_with_no_output() {
    let s = Scratch::new("allow");
    s.put(&s.fence("s-1", NOW + 1_000));
    let read = pre("s-1", "Read", json!({"file_path": s.root.join("src/a.rs")}));
    assert_eq!(s.ask(&read), Some(None));
    let rg = pre("s-1", "Bash", json!({"command": "rg -n foo src"}));
    assert_eq!(s.ask(&rg), Some(None));
}

#[test]
fn a_fenced_session_is_denied_the_rest() {
    let s = Scratch::new("deny");
    s.put(&s.fence("s-1", NOW + 1_000));
    let write = pre("s-1", "Write", json!({"file_path": s.root.join("x")}));
    assert_eq!(reason(s.ask(&write)), NOT_LISTED);
    let mcp = pre("s-1", "mcp__shardx__browser_click", json!({}));
    assert_eq!(reason(s.ask(&mcp)), NOT_LISTED);
    let out = pre("s-1", "Read", json!({"file_path": "/etc/passwd"}));
    assert_eq!(reason(s.ask(&out)), OUTSIDE);
    let chain = pre("s-1", "Bash", json!({"command": "rg foo; ls"}));
    assert!(reason(s.ask(&chain)).contains("operators"));
}

#[test]
fn another_session_is_not_fenced_by_this_fence() {
    let s = Scratch::new("other");
    s.put(&s.fence("s-1", NOW + 1_000));
    assert!(s.ask(&pre("s-2", "Write", json!({}))).is_none());
}

#[test]
fn an_expired_fence_denies_everything() {
    let s = Scratch::new("expired");
    s.put(&s.fence("s-1", NOW));
    let read = pre("s-1", "Read", json!({"file_path": s.root.join("src/a.rs")}));
    assert_eq!(reason(s.ask(&read)), EXPIRED);
    assert_eq!(
        reason(s.ask(&pre("s-1", "Bash", json!({"command": "rg x"})))),
        EXPIRED
    );
}

#[test]
fn a_fence_file_that_cannot_be_trusted_denies() {
    let s = Scratch::new("corrupt");
    let path = fence_path(&s.data, "s-1").unwrap();
    std::fs::write(&path, b"not json").unwrap();
    assert_eq!(reason(s.ask(&pre("s-1", "Read", json!({})))), BAD_INPUT);
    let other = s.fence("s-2", NOW + 1_000);
    std::fs::write(&path, other.to_bytes()).unwrap();
    assert_eq!(reason(s.ask(&pre("s-1", "Read", json!({})))), BAD_INPUT);
    std::fs::write(&path, vec![b' '; 40_000]).unwrap();
    assert_eq!(reason(s.ask(&pre("s-1", "Read", json!({})))), BAD_INPUT);
}

#[cfg(unix)]
#[test]
fn a_fence_that_is_a_link_is_not_followed() {
    let s = Scratch::new("link");
    let real = s.base.join("real.json");
    std::fs::write(&real, s.fence("s-1", NOW + 1_000).to_bytes()).unwrap();
    let path = fence_path(&s.data, "s-1").unwrap();
    std::os::unix::fs::symlink(&real, &path).unwrap();
    let read = pre("s-1", "Read", json!({"file_path": s.root.join("src/a.rs")}));
    assert_eq!(reason(s.ask(&read)), BAD_INPUT);
}

#[test]
fn a_session_name_that_is_not_a_file_name_has_no_fence() {
    let s = Scratch::new("names");
    assert!(fence_path(&s.data, "../x").is_none());
    assert!(s.ask(&pre("../x", "Write", json!({}))).is_none());
    assert!(s.ask(&pre("", "Write", json!({}))).is_none());
    assert!(s.ask(&json!({"hook_event_name": "PreToolUse"})).is_none());
}

#[test]
fn a_slow_decision_is_denied_within_the_bound() {
    let s = Scratch::new("slow");
    s.put(&s.fence("s-1", NOW + 1_000));
    let slow: Resolve = Arc::new(|p: &Path| {
        std::thread::sleep(Duration::from_secs(5));
        std::fs::canonicalize(p).ok()
    });
    let read = pre("s-1", "Read", json!({"file_path": "src/a.rs"}));
    let started = Instant::now();
    let out = answer_with(&read, &s.data, NOW, slow, Duration::from_millis(200));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(reason(Some(out.unwrap())), TOO_SLOW);
}

#[test]
fn the_deny_output_has_the_shape_claude_code_reads() {
    let v = deny_value("no");
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny");
    assert_eq!(v["hookSpecificOutput"]["permissionDecisionReason"], "no");
}
