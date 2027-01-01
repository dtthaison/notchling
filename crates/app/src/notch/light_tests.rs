use std::path::{Path, PathBuf};

use notchling_engine::transcript::agent;
use notchling_engine::transcript::snapshot::Snapshot;
use serde_json::json;

use crate::testutil::Scratch;
use crate::tools::foreign;

pub(super) fn long_agent_transcript(turns: usize) -> String {
    let mut out =
        vec![json!({"v": 1, "t": "meta", "ts": 1, "id": "s", "cwd": "work", "model": "m"})];
    for t in 0..turns {
        let call = format!("c{t}");
        let reply = format!(
            "Reply {t} {}",
            "word ".repeat(if t % 50 == 7 { 900 } else { 3 })
        );
        out.extend([
            json!({"v": 1, "t": "user", "ts": 2, "id": format!("u{t}"), "text": format!("Part {t}")}),
            json!({"v": 1, "t": "turn_start", "ts": 2, "turn": t, "model": "m"}),
            json!({"v": 1, "t": "assistant", "ts": 3, "id": format!("a{t}"), "turn": t, "blocks": [
                {"type": "thinking", "text": "Considering"},
                {"type": "text", "text": reply},
                {"type": "tool_use", "id": call, "name": "Bash", "input": {"command": "ls"}},
            ]}),
            json!({"v": 1, "t": "tool_result", "ts": 4, "call": call, "error": false,
                   "content": [{"type": "text", "text": "ok"}]}),
            json!({"v": 1, "t": "note", "ts": 4, "text": format!("Noted {t}")}),
            json!({"v": 1, "t": "turn_end", "ts": 5, "turn": t, "reason": "done"}),
        ]);
    }
    out.extend([
        json!({"v": 1, "t": "user", "ts": 6, "id": "last", "text": "Now run it"}),
        json!({"v": 1, "t": "turn_start", "ts": 6, "turn": turns, "model": "m"}),
        json!({"v": 1, "t": "assistant", "ts": 7, "id": "open", "turn": turns, "blocks": [
            {"type": "tool_use", "id": "running", "name": "Bash", "input": {"command": "cargo test"}},
        ]}),
    ]);
    out.iter().map(|line| format!("{line}\n")).collect()
}

pub(super) fn same_text(shown: &Snapshot, whole: &Snapshot) {
    let said =
        |s: &Snapshot| -> Vec<_> { s.lines.iter().map(|l| (l.kind, l.text.clone())).collect() };
    assert_eq!(said(shown), said(whole));
    assert_eq!(shown.last_prompt, whole.last_prompt);
    assert_eq!(shown.activity, whole.activity);
    assert_eq!(shown.question.is_some(), whole.question.is_some());
    assert_eq!(shown.subagents_active, whole.subagents_active);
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

fn compare(path: &str) {
    let light = foreign::snapshot(&agent::latest(path));
    let whole = foreign::snapshot(&agent::read(path));
    same_text(&light, &whole);
}

#[test]
fn the_notch_says_the_same_through_the_light_reader_over_the_fixtures() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    jsonl_under(&crates.join("agent/tests/fixtures"), &mut files);
    jsonl_under(
        &crates.join("engine/tests/fixtures/conformance/notchling/sessions"),
        &mut files,
    );
    assert!(files.len() >= 4, "{files:?}");
    for file in files {
        compare(&file.to_string_lossy());
    }
}

#[test]
fn the_notch_says_the_same_for_a_last_reply_longer_than_it_shows() {
    let s = Scratch::new("light-long-reply");
    let reply = |n: usize| {
        let text = format!("Reply {n} {}The end.", "word ".repeat(900));
        json!({"v": 1, "t": "assistant", "ts": n, "id": format!("a{n}"), "turn": 1,
            "blocks": [{"type": "text", "text": text}]})
    };
    let path = s.write("long.jsonl", &format!("{}\n{}\n", reply(1), reply(2)));
    compare(&path.to_string_lossy());
}

#[test]
fn the_notch_says_the_same_through_the_light_reader_for_a_long_conversation_as_it_grows() {
    let s = Scratch::new("light-long");
    let text = long_agent_transcript(500);
    let lines: Vec<&str> = text.lines().collect();
    let path = s.write("long.jsonl", "");
    let path = path.to_string_lossy().into_owned();
    let mut written = String::new();
    for some in lines.chunks(lines.len() / 4) {
        for line in some {
            written.push_str(line);
            written.push('\n');
        }
        s.write("long.jsonl", &written);
        compare(&path);
    }
    let light = agent::latest(&path);
    assert!(
        light.items.len() < agent::read(&path).items.len() / 4,
        "the light reader keeps only the newest"
    );
    assert_eq!(light.activity.as_deref(), Some("Ran cargo test"));
}
