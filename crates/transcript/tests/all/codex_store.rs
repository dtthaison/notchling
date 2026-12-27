use crate::memory::fixture::Folder;
use crate::memory::heap::live_mb;
use crate::memory::in_a_process_of_its_own;
use crate::memory::rollouts::{add_lines, tool_turn};
use notchling_transcript::transcript::codex::{self, Parser, LATEST_ITEMS};
use notchling_transcript::transcript::model::{ChatItem, Conversation, ItemKind};
use serde_json::{json, Value};

const CONVERSATIONS: usize = 12;

const HELD_MB: f64 = 35.0;

const NOTCH_ROWS: usize = 8;

const NOTCH_MB: f64 = 2.0;

const TURNS: usize = 420;

fn rollouts(folder: &Folder, count: usize) -> Vec<String> {
    let first = folder.0.join("rollout-00.jsonl");
    let turns: Vec<Value> = (0..TURNS)
        .flat_map(|n| tool_turn(n, 2_000 + n % 11 * 1_500))
        .collect();
    add_lines(&first, &turns);
    (0..count)
        .map(|n| {
            let path = folder.0.join(format!("rollout-{n:02}.jsonl"));
            if n > 0 {
                std::fs::copy(&first, &path).expect("copy");
            }
            path.to_string_lossy().into_owned()
        })
        .collect()
}

#[test]
fn whole_conversations_stay_under_the_byte_limit_and_read_the_same_again() {
    let this = "codex_store::whole_conversations_stay_under_the_byte_limit_and_read_the_same_again";
    if !in_a_process_of_its_own(this) {
        return;
    }
    let folder = Folder::new("codex-budget");
    let paths = rollouts(&folder, CONVERSATIONS);
    let first = codex::read(&paths[0]);
    let copy = live_mb();
    let second = codex::read_shared(&paths[1]);
    let one = live_mb() - copy;
    drop(second);
    for path in &paths {
        drop(codex::read_shared(path));
    }
    let held = live_mb() - copy + one;
    println!("memory: one whole conversation {one:.1} MB, {CONVERSATIONS} of them {held:.1} MB");
    assert!(
        held < HELD_MB,
        "{CONVERSATIONS} conversations hold {held:.1} MB of heap, the limit is {HELD_MB} MB"
    );
    assert!(!codex::is_current(&paths[0]), "the first one was dropped");
    assert!(
        codex::read(&paths[0]) == first,
        "a conversation read again shows what it showed before"
    );
    let open = &paths[0];
    for (n, other) in paths[1..].iter().enumerate() {
        add_lines(open.as_ref(), &tool_turn(TURNS + n, 3_000));
        let grown = codex::read_shared(open).items.len();
        assert_eq!(grown, first.items.len() + 2 * (n + 1), "it keeps its start");
        drop(codex::read_shared(other));
        assert!(codex::is_current(open), "the open one is never the oldest");
    }
}

#[test]
fn the_notchs_rows_keep_only_the_latest_items() {
    if !in_a_process_of_its_own("codex_store::the_notchs_rows_keep_only_the_latest_items") {
        return;
    }
    let folder = Folder::new("codex-latest");
    let paths = rollouts(&folder, NOTCH_ROWS);
    let before = live_mb();
    for path in &paths {
        assert_eq!(codex::latest(path).items.len(), LATEST_ITEMS);
    }
    let held = live_mb() - before;
    println!("memory: the latest items of {NOTCH_ROWS} conversations {held:.2} MB");
    assert!(
        held < NOTCH_MB,
        "{NOTCH_ROWS} rows hold {held:.1} MB of heap, the limit is {NOTCH_MB} MB"
    );
    assert!(
        !codex::is_current(&paths[0]),
        "no whole conversation is kept"
    );
}

fn line(kind: &str, payload: Value) -> Value {
    json!({"timestamp": "2026-12-20T10:00:00.000Z", "type": kind, "payload": payload})
}

fn call(id: &str, command: &str) -> Value {
    let arguments = json!({"command": ["bash", "-lc", command]}).to_string();
    line(
        "response_item",
        json!({"type": "function_call", "name": "shell", "call_id": id, "arguments": arguments}),
    )
}

fn output(id: &str) -> Value {
    line(
        "response_item",
        json!({"type": "function_call_output", "call_id": id, "output": "row\n".repeat(50)}),
    )
}

fn said(role: &str, text: &str) -> Value {
    let kind = if role == "user" {
        "input_text"
    } else {
        "output_text"
    };
    line(
        "response_item",
        json!({"type": "message", "role": role, "content": [
            {"type": kind, "text": text},
        ]}),
    )
}

fn thought(text: &str) -> Value {
    line(
        "response_item",
        json!({"type": "reasoning", "summary": [{"type": "summary_text", "text": text}]}),
    )
}

fn event(kind: &str) -> Value {
    line("event_msg", json!({"type": kind, "duration_ms": 1500}))
}

fn steps(numbers: std::ops::Range<usize>) -> Vec<Value> {
    numbers
        .flat_map(|n| {
            let id = format!("c{n}");
            [
                thought(&format!("Look at part {n}.")),
                call(&id, &format!("cargo test part_{n}")),
                output(&id),
            ]
        })
        .collect()
}

fn talk(numbers: std::ops::Range<usize>) -> Vec<Value> {
    numbers
        .flat_map(|n| {
            [
                event("task_started"),
                said("user", &format!("Prompt {n}")),
                said("assistant", &format!("Reply {n}")),
                event("task_complete"),
            ]
        })
        .collect()
}

fn rounds() -> Vec<Vec<Value>> {
    vec![
        vec![
            line("session_meta", json!({"id": "s", "cwd": "/w"})),
            line(
                "turn_context",
                json!({"model": "gpt-5.5-codex", "effort": "high"}),
            ),
            said("user", "Port the parser."),
        ],
        vec![event("task_started"), said("assistant", "On it.")],
        vec![call("slow", "cargo build"), call("slower", "cargo doc")],
        steps(0..40),
        steps(40..400),
        vec![output("slower")],
        steps(400..410),
        vec![output("slow"), thought("Done?")],
        vec![call("next", "git status")],
        vec![event("task_complete")],
        talk(0..20),
        talk(20..300),
        vec![event("task_started"), call("cut", "sleep 9")],
        vec![event("turn_aborted")],
        vec![line(
            "event_msg",
            json!({"type": "error", "message": "No."}),
        )],
        talk(300..302),
    ]
}

fn whole(path: &str) -> Conversation {
    let text = std::fs::read_to_string(path).expect("read");
    let mut parser = Parser::new();
    for line in text.lines() {
        parser.consume(line.as_bytes());
    }
    parser.conversation()
}

fn glimpse(conversation: &Conversation) -> Vec<(String, String)> {
    let line = |item: &ChatItem| match &item.kind {
        ItemKind::User { text, .. } | ItemKind::Assistant { text } => {
            Some((item.id.clone(), text.clone()))
        }
        ItemKind::Tools(calls) => {
            let calls: Vec<_> = calls.iter().map(|c| (c.kind, &c.title)).collect();
            Some((item.id.clone(), format!("{calls:?}")))
        }
        _ => None,
    };
    let lines: Vec<_> = conversation.items.iter().filter_map(line).collect();
    lines[lines.len().saturating_sub(LATEST_ITEMS)..].to_vec()
}

fn last_reply(conversation: &Conversation) -> Option<&ChatItem> {
    let is_reply = |item: &&ChatItem| matches!(item.kind, ItemKind::Assistant { .. });
    conversation.items.iter().rev().find(is_reply)
}

fn assert_same(path: &str, when: &str) -> Option<String> {
    let (got, want) = (codex::latest(path), whole(path));
    assert_eq!(glimpse(&got), glimpse(&want), "{when}: the lines");
    assert_eq!(last_reply(&got), last_reply(&want), "{when}: the reply");
    assert_eq!(got.activity, want.activity, "{when}: the activity");
    assert_eq!(got.facts, want.facts, "{when}: the facts");
    want.activity
}

#[test]
fn the_latest_items_say_what_the_whole_conversation_says() {
    let folder = Folder::new("codex-same");
    let grown = folder.0.join("grown.jsonl");
    let mut activities = Vec::new();
    for (n, round) in rounds().iter().enumerate() {
        add_lines(&grown, round);
        let fresh = folder.0.join(format!("fresh-{n}.jsonl"));
        std::fs::copy(&grown, &fresh).expect("copy");
        activities.extend(assert_same(
            &grown.to_string_lossy(),
            &format!("grown to round {n}"),
        ));
        assert_same(&fresh.to_string_lossy(), &format!("read at round {n}"));
    }
    let prompts = glimpse(&codex::latest(&grown.to_string_lossy()));
    assert!(prompts.iter().any(|(_, text)| text == "Prompt 301"));
    for open in ["cargo doc", "cargo build"] {
        assert!(
            activities.iter().any(|a| a.contains(open)),
            "a call left open for hundreds of steps still names the work: {activities:?}"
        );
    }
}
