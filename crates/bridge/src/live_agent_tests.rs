use super::backend::BridgeBackend;
use super::foreign::{self, ForeignRow};
use super::live::{ActingOff, LiveBackend, Sources};
use super::model::Session;
use notchling_engine::sessions::testutil::TempDir;
use notchling_engine::transcript::agent;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const NOW_MS: f64 = 1_796_421_000_000.0;

struct OneRow(ForeignRow);

impl Sources for OneRow {
    fn claude_sessions(&self) -> Vec<Session> {
        Vec::new()
    }
    fn foreign_rows(&self) -> Vec<ForeignRow> {
        vec![self.0.clone()]
    }
    fn now_ms(&self) -> f64 {
        NOW_MS
    }
}

fn listed_as_the_whole_conversation_says(dir: &TempDir, path: &Path, working: bool) -> Session {
    let row = ForeignRow {
        id: "notchling:5a1b0001".into(),
        name: "Fix the failing test".into(),
        project: "demo".into(),
        cwd: dir.root().to_string_lossy().into_owned(),
        since_ms: NOW_MS - 60_000.0,
        working,
        needs_input: false,
        transcript_path: Some(path.to_string_lossy().into_owned()),
        turn_failed: None,
    };
    let mut whole = foreign::session(&row, working, None).expect("a session");
    foreign::enrich(&mut whole, &agent::read(&path.to_string_lossy()));
    let listed = LiveBackend::new(OneRow(row), ActingOff).sessions();
    assert_eq!(listed, [whole.clone()], "{}", path.display());
    whole
}

fn as_it_grows(name: &str, lines: &[Value], step: usize) -> Session {
    let dir = TempDir::new(name);
    let mut written = String::new();
    let mut running = None;
    for some in lines.chunks(step) {
        for line in some {
            written.push_str(&format!("{line}\n"));
        }
        let path = dir.write("session.jsonl", &written);
        listed_as_the_whole_conversation_says(&dir, &path, false);
        running = Some(listed_as_the_whole_conversation_says(&dir, &path, true));
    }
    running.expect("lines")
}

fn said(session: &Session) -> &str {
    session
        .last_message
        .as_ref()
        .map_or("", |m| m.text.as_str())
}

fn begun(turn: usize) -> Vec<Value> {
    vec![
        json!({"v": 1, "t": "user", "ts": 2, "id": format!("u{turn}"), "text": "Run the tests"}),
        json!({"v": 1, "t": "turn_start", "ts": 2, "turn": turn, "model": "qwen"}),
    ]
}

fn reply(turn: usize, text: &str) -> Value {
    json!({"v": 1, "t": "assistant", "ts": 3, "id": format!("a{turn}"), "turn": turn,
        "blocks": [{"type": "text", "text": text}]})
}

fn call(turn: usize) -> Value {
    json!({"v": 1, "t": "assistant", "ts": 3, "id": format!("c{turn}"), "turn": turn,
        "blocks": [{"type": "tool_use", "id": format!("call{turn}"), "name": "Bash",
            "input": {"command": "cargo test"}}]})
}

fn result(turn: usize, error: bool) -> Value {
    json!({"v": 1, "t": "tool_result", "ts": 4, "call": format!("call{turn}"), "error": error,
        "content": [{"type": "text", "text": "1 failed"}]})
}

fn ended(turn: usize, reason: &str) -> Value {
    json!({"v": 1, "t": "turn_end", "ts": 5, "turn": turn, "reason": reason,
        "error": "The model is gone."})
}

fn used() -> Value {
    json!({"v": 1, "t": "usage", "ts": 4, "input": 900, "output": 100, "model": "qwen"})
}

fn long(start: &str) -> String {
    format!("{start} {}The end.", "word ".repeat(900))
}

fn jsonl_under(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("a folder").flatten() {
        let path = entry.path();
        if path.is_dir() {
            jsonl_under(&path, out);
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}

#[test]
fn the_phones_row_is_the_whole_conversations_over_the_fixtures() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    jsonl_under(&crates.join("agent/tests/fixtures"), &mut files);
    jsonl_under(
        &crates.join("engine/tests/fixtures/conformance/notchling/sessions"),
        &mut files,
    );
    assert!(files.len() >= 4, "{files:?}");
    let dir = TempDir::new("bridge-agent-fixtures");
    for file in files {
        listed_as_the_whole_conversation_says(&dir, &file, false);
        listed_as_the_whole_conversation_says(&dir, &file, true);
    }
}

#[test]
fn a_long_last_reply_reaches_the_phone_from_its_start() {
    let mut lines = begun(1);
    lines.extend([
        reply(1, &long("Start of the reply.")),
        used(),
        ended(1, "done"),
    ]);
    let session = as_it_grows("bridge-agent-long-reply", &lines, 1);
    assert!(
        said(&session).starts_with("Start of the reply."),
        "{}",
        said(&session)
    );
    assert_eq!(said(&session).chars().count(), 240);
    assert!(session.facts.is_some());
}

#[test]
fn a_running_tool_is_the_phones_activity() {
    let mut lines = begun(1);
    lines.extend([reply(1, "I will run the tests."), used(), call(1)]);
    let session = as_it_grows("bridge-agent-running-tool", &lines, 1);
    assert_eq!(said(&session), "I will run the tests.");
    assert!(session.activity.is_some());
}

#[test]
fn a_failed_turn_says_the_same_to_the_phone() {
    let mut lines = begun(1);
    lines.extend([
        reply(1, &long("Before it failed.")),
        call(1),
        result(1, true),
        used(),
        ended(1, "error"),
    ]);
    let session = as_it_grows("bridge-agent-error", &lines, 1);
    assert!(said(&session).starts_with("Before it failed."));
    assert_eq!(session.activity, None);
}

#[test]
fn an_interrupted_turn_says_the_same_to_the_phone() {
    let mut lines = begun(1);
    lines.extend([reply(1, &long("Before it stopped.")), ended(1, "done")]);
    lines.extend(begun(2));
    lines.extend([call(2), ended(2, "interrupted")]);
    let session = as_it_grows("bridge-agent-interrupted", &lines, 1);
    assert!(said(&session).starts_with("Before it stopped."));
    assert_eq!(session.activity, None);
}

#[test]
fn a_reply_far_behind_the_newest_items_still_reaches_the_phone_whole() {
    let mut lines = Vec::new();
    for turn in 0..90 {
        lines.extend(begun(turn));
        lines.extend([
            reply(turn, &long(&format!("Reply {turn} starts here."))),
            call(turn),
            result(turn, false),
            ended(turn, "done"),
        ]);
    }
    lines.extend(
        (0..400).map(|n| json!({"v": 1, "t": "note", "ts": 6, "text": format!("Note {n}")})),
    );
    lines.extend(begun(90));
    lines.push(call(90));
    let step = lines.len() / 5;
    let session = as_it_grows("bridge-agent-far-reply", &lines, step);
    assert!(said(&session).starts_with("Reply 89 starts here."));
    assert!(session.activity.is_some());
}
