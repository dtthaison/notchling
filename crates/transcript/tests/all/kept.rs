use notchling_transcript::transcript::model::{Conversation, TaskStatus};
use notchling_transcript::transcript::{agent, codex, conversation};
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

const TURNS: usize = 350;
const LATE: usize = TURNS - 165;
const OTHERS: usize = 60;
const TAIL: usize = 4_000_000;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("nl-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("make the folder");
        Folder(dir)
    }

    fn write(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, text).expect("write");
        path.to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn append(path: &str, text: &str) {
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open");
    file.write_all(text.as_bytes()).expect("append");
}

fn lines(values: &[Value]) -> String {
    values.iter().map(|v| format!("{v}\n")).collect()
}

fn output(n: usize) -> String {
    format!("row {n} of the output\n").repeat(600)
}

struct Kind {
    name: &'static str,
    opening: String,
    turn: fn(usize) -> String,
    last: String,
    read: fn(&str) -> Arc<Conversation>,
    whole: fn(&str) -> Conversation,
}

fn assert_same(kind: &Kind, when: &str, path: &str) -> Arc<Conversation> {
    let text = std::fs::read_to_string(path).expect("read");
    let want = (kind.whole)(&text);
    let got = (kind.read)(path);
    let ids = |c: &Conversation| -> Vec<String> { c.items.iter().map(|i| i.id.clone()).collect() };
    assert_eq!(ids(&got), ids(&want), "{}: the ids {when}", kind.name);
    for (at, (got, want)) in got.items.iter().zip(&want.items).enumerate() {
        assert!(got == want, "{}: item {at} {when}", kind.name);
    }
    let facts = |c: &Conversation| Conversation {
        items: Vec::new(),
        ..c.clone()
    };
    assert_eq!(facts(&got), facts(&want), "{}: the facts {when}", kind.name);
    got
}

fn grows_after_others_were_read(kind: &Kind) -> Arc<Conversation> {
    let folder = Folder::new(kind.name);
    let path = folder.write("long.jsonl", &kind.opening);
    assert_same(kind, "at the start", &path);
    let mut wrote = 0;
    for from in (0..TURNS).step_by(70) {
        let text: String = (from..from + 70).map(kind.turn).collect();
        wrote += text.len();
        append(&path, &text);
        (kind.read)(&path);
    }
    assert!(wrote > TAIL + TAIL / 10, "{wrote} bytes after the start");
    assert_same(kind, "before the others", &path);
    let others: Vec<String> = (0..OTHERS)
        .map(|n| folder.write(&format!("other{n:02}.jsonl"), &kind.opening))
        .collect();
    let read_others = |some: &[String]| {
        for other in some {
            assert!(!(kind.read)(other).items.is_empty());
        }
    };
    read_others(&others[..20]);
    append(&path, &(kind.turn)(TURNS));
    assert_same(kind, "grown after 20 others", &path);
    read_others(&others);
    assert_same(kind, "unchanged after 60 others", &path);
    read_others(&others);
    append(&path, &kind.last);
    assert_same(kind, "grown after 60 others", &path)
}

fn claude(side: bool, kind: &str, message: Value, extra: Value) -> Value {
    let mut line = json!({
        "type": kind, "isSidechain": side, "gitBranch": "agent/kept",
        "timestamp": "2026-12-20T10:00:00.000Z", "message": message,
    });
    for (key, value) in extra.as_object().expect("an object") {
        line[key] = value.clone();
    }
    line
}

fn claude_call(side: bool, id: &str, name: &str, input: Value) -> Value {
    claude(
        side,
        "assistant",
        json!({
            "id": format!("msg-{id}"), "role": "assistant", "model": "claude-opus-5-5",
            "content": [{"type": "tool_use", "id": id, "name": name, "input": input}],
            "usage": {"input_tokens": 10, "cache_read_input_tokens": 900, "output_tokens": 20},
        }),
        json!({}),
    )
}

fn claude_result(side: bool, id: &str, text: &str, detail: Value) -> Value {
    claude(
        side,
        "user",
        json!({"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": id, "content": text},
        ]}),
        json!({"toolUseResult": detail}),
    )
}

fn launched(id: &str) -> String {
    format!(
        "Command running in background with ID: {id}. Output is being written to: /tmp/kept/{id}.output"
    )
}

fn claude_opening(side: bool) -> String {
    let said = |text: &str| {
        claude(
            side,
            "user",
            json!({"role": "user", "content": text}),
            json!({}),
        )
    };
    lines(&[
        said("Watch the build, then port the parser."),
        claude_call(side, "t-watch", "Bash", json!({"command": "cargo watch"})),
        claude_result(side, "t-watch", &launched("bwatch"), json!({"stdout": ""})),
        claude_call(side, "t-task", "TaskCreate", json!({"subject": "Port it"})),
        claude_result(
            side,
            "t-task",
            "Task #1 created",
            json!({"task": {"id": "1", "subject": "Port it"}}),
        ),
        claude_call(side, "t-agent", "Task", json!({"description": "Look"})),
        claude_result(
            side,
            "t-agent",
            "Found it",
            json!({"agentId": "a-look", "status": "completed"}),
        ),
        claude_call(side, "t-edit", "Edit", json!({"file_path": "/w/first.rs"})),
        claude_result(
            side,
            "t-edit",
            "Updated",
            json!({"filePath": "/w/first.rs"}),
        ),
    ])
}

fn claude_turn(side: bool, n: usize) -> String {
    let id = format!("t{n}");
    let out = output(n);
    let mut turn = vec![
        claude(
            side,
            "user",
            json!({"role": "user", "content": format!("Turn {n}")}),
            json!({}),
        ),
        claude(
            side,
            "assistant",
            json!({"role": "assistant", "content": [
                {"type": "text", "text": format!("Working on part {n}.")},
            ]}),
            json!({}),
        ),
        claude_call(
            side,
            &id,
            "Bash",
            json!({"command": format!("cargo test part_{n}")}),
        ),
        claude_result(side, &id, &out, json!({"stdout": out})),
        json!({"type": "system", "isSidechain": side, "subtype": "turn_duration", "durationMs": 1500}),
    ];
    if n.is_multiple_of(5) {
        turn.insert(
            1,
            claude(
                side,
                "assistant",
                json!({"role": "assistant", "content": [
                    {"type": "thinking", "thinking": "Which file first?"},
                ]}),
                json!({}),
            ),
        );
    }
    if n == LATE {
        turn.insert(
            3,
            claude_call(side, "t-late", "Bash", json!({"command": "cargo doc"})),
        );
    }
    lines(&turn)
}

fn claude_last(side: bool) -> String {
    lines(&[
        claude_result(side, "t-late", &launched("blate"), json!({"stdout": ""})),
        claude_call(side, "t-more", "Bash", json!({"command": "git status"})),
    ])
}

fn whole_claude(text: &str, mut parser: conversation::Parser) -> Conversation {
    for line in text.lines() {
        parser.consume(line.as_bytes());
    }
    parser.conversation()
}

fn check_claude(got: &Conversation, turns: usize) {
    let shells: Vec<&str> = got.shells.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(shells, ["bwatch", "blate"]);
    assert_eq!(got.tasks.len(), 1);
    assert_eq!(got.tasks[0].status, TaskStatus::Pending);
    assert_eq!(got.finished_agents["a-look"], "completed");
    assert_eq!(got.facts.turns, turns as u64);
    assert_eq!(got.facts.commands, turns as u64 + 3);
    assert_eq!(got.facts.files, ["/w/first.rs"]);
    assert_eq!(got.items.len(), 500);
}

#[test]
fn a_session_keeps_its_shells_tasks_counts_and_ids_while_others_are_read() {
    let got = grows_after_others_were_read(&Kind {
        name: "session",
        opening: claude_opening(false),
        turn: |n| claude_turn(false, n),
        last: claude_last(false),
        read: conversation::read_shared,
        whole: |text| whole_claude(text, conversation::Parser::new()),
    });
    check_claude(&got, TURNS + 1);
}

#[test]
fn a_subagent_keeps_its_shells_tasks_counts_and_ids_while_others_are_read() {
    let got = grows_after_others_were_read(&Kind {
        name: "subagent",
        opening: claude_opening(true),
        turn: |n| claude_turn(true, n),
        last: claude_last(true),
        read: conversation::read_subagent_shared,
        whole: |text| whole_claude(text, conversation::Parser::for_subagent()),
    });
    check_claude(&got, TURNS + 1);
}

fn codex(kind: &str, payload: Value) -> Value {
    json!({"timestamp": "2026-12-20T10:00:00.000Z", "type": kind, "payload": payload})
}

fn codex_call(id: &str, command: &str) -> Value {
    let arguments = json!({"command": ["bash", "-lc", command]}).to_string();
    codex(
        "response_item",
        json!({"type": "function_call", "name": "shell", "call_id": id, "arguments": arguments}),
    )
}

fn codex_opening() -> String {
    lines(&[
        codex("session_meta", json!({"id": "s", "cwd": "/w"})),
        codex(
            "turn_context",
            json!({"model": "gpt-5.5-codex", "effort": "high"}),
        ),
        codex(
            "response_item",
            json!({"type": "message", "role": "user", "content": [
                {"type": "input_text", "text": "Port the parser."},
            ]}),
        ),
    ])
}

fn codex_turn(n: usize) -> String {
    lines(&[
        codex("event_msg", json!({"type": "task_started"})),
        codex(
            "response_item",
            json!({"type": "message", "role": "assistant", "content": [
                {"type": "output_text", "text": format!("Working on part {n}.")},
            ]}),
        ),
        codex_call(&format!("c{n}"), &format!("cargo test part_{n}")),
        codex(
            "response_item",
            json!({"type": "function_call_output", "call_id": format!("c{n}"), "output": output(n)}),
        ),
        codex(
            "event_msg",
            json!({"type": "task_complete", "duration_ms": 1500}),
        ),
    ])
}

#[test]
fn a_codex_session_keeps_its_counts_and_ids_while_others_are_read() {
    let got = grows_after_others_were_read(&Kind {
        name: "codex",
        opening: codex_opening(),
        turn: codex_turn,
        last: lines(&[
            codex("event_msg", json!({"type": "task_started"})),
            codex_call("c-more", "git status"),
        ]),
        read: codex::read_shared,
        whole: |text| {
            let mut parser = codex::Parser::new();
            for line in text.lines() {
                parser.consume(line.as_bytes());
            }
            parser.conversation()
        },
    });
    assert_eq!(got.facts.turns, TURNS as u64 + 1);
    assert_eq!(got.facts.commands, TURNS as u64 + 2);
    assert!(got.activity.is_some());
}

fn own_turn(n: usize) -> String {
    lines(&[
        json!({"v": 1, "t": "user", "ts": 1000, "id": format!("u{n}"), "text": format!("Turn {n}")}),
        json!({"v": 1, "t": "turn_start", "ts": 1000, "turn": n, "model": "m"}),
        json!({"v": 1, "t": "assistant", "ts": 1500, "id": format!("a{n}"), "turn": n, "blocks": [
            {"type": "text", "text": format!("Working on part {n}.")},
            {"type": "tool_use", "id": format!("c{n}"), "name": "Bash",
             "input": {"command": format!("cargo test part_{n}")}},
        ]}),
        json!({"v": 1, "t": "tool_result", "ts": 1700, "call": format!("c{n}"), "error": false,
               "content": [{"type": "text", "text": output(n)}]}),
        json!({"v": 1, "t": "usage", "ts": 1800, "input": 900, "output": 20, "cached": 100}),
        json!({"v": 1, "t": "turn_end", "ts": 2000, "turn": n, "reason": "done"}),
    ])
}

#[test]
fn a_notchling_agent_session_keeps_its_counts_and_ids_while_others_are_read() {
    let todos = json!({"todos": [{"content": "Port it", "status": "in_progress"}]});
    let got = grows_after_others_were_read(&Kind {
        name: "agent",
        opening: lines(&[
            json!({"v": 1, "t": "meta", "ts": 1, "id": "s", "cwd": "/w", "model": "m"}),
            json!({"v": 1, "t": "note", "ts": 1, "text": "Started"}),
            json!({"v": 1, "t": "assistant", "ts": 2, "id": "a", "turn": 0, "blocks": [
                {"type": "tool_use", "id": "todo", "name": "TodoWrite", "input": todos},
            ]}),
        ]),
        turn: own_turn,
        last: lines(&[
            json!({"v": 1, "t": "note", "ts": 3000, "text": "One more"}),
            json!({"v": 1, "t": "turn_start", "ts": 3000, "turn": 900, "model": "m"}),
        ]),
        read: agent::read_shared,
        whole: agent::parse,
    });
    assert_eq!(got.tasks.len(), 1);
    assert_eq!(got.facts.turns, TURNS as u64 + 1);
    assert_eq!(got.facts.input_tokens, 900 * (TURNS as u64 + 1));
}
