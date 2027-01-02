use super::memory::fixture::{append, write_session, Folder};
use super::memory::heap::live_mb;
use super::memory::in_a_process_of_its_own;
use notchling_transcript::transcript::limits::{self, Limits};
use notchling_transcript::transcript::open::Hold;
use notchling_transcript::transcript::tail::PARSED_BYTES;
use notchling_transcript::transcript::{agent, codex, conversation, model::Conversation};
use serde_json::{json, Value};
use std::io::Write;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const SESSIONS: usize = 40;

const AGENTS: usize = 30;

fn stored(name: &str) -> limits::Stored {
    limits::held()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no store called {name}"))
}

fn parsed() -> u64 {
    PARSED_BYTES.load(Ordering::Relaxed)
}

fn add(path: &str, line: &Value) -> u64 {
    let text = format!("{line}\n");
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open");
    file.write_all(text.as_bytes()).expect("append");
    text.len() as u64
}

fn sessions(folder: &Folder) -> Vec<String> {
    (0..SESSIONS)
        .map(|n| write_session(&folder.0, &format!("s{n:02}"), 1_000_000))
        .collect()
}

fn words(seed: usize, bytes: usize) -> String {
    let word = format!("ledger{seed} ");
    word.repeat(bytes / word.len() + 1)
}

fn agent_text(n: usize, turns: usize, reply: usize) -> String {
    let mut out =
        vec![json!({"v": 1, "t": "meta", "ts": 1, "id": "s", "cwd": "work", "model": "m"})];
    for t in 0..turns {
        let call = format!("c{t}");
        out.extend([
            json!({"v": 1, "t": "user", "ts": 2, "id": format!("u{t}"), "text": format!("Part {t}")}),
            json!({"v": 1, "t": "turn_start", "ts": 2, "turn": t, "model": "m"}),
            json!({"v": 1, "t": "assistant", "ts": 3, "id": format!("a{t}"), "turn": t, "blocks": [
                {"type": "text", "text": words(n + t, reply)},
                {"type": "tool_use", "id": call, "name": "Bash", "input": {"command": "ls"}},
            ]}),
            json!({"v": 1, "t": "tool_result", "ts": 4, "call": call, "error": false,
                   "content": [{"type": "text", "text": words(t, 2_000)}]}),
            json!({"v": 1, "t": "turn_end", "ts": 5, "turn": t, "reason": "done"}),
        ]);
    }
    out.iter().map(|line| format!("{line}\n")).collect()
}

fn agents(folder: &Folder, count: usize, turns: usize, reply: usize) -> Vec<String> {
    (0..count)
        .map(|n| {
            let path = folder.0.join(format!("agent{n:02}.jsonl"));
            std::fs::write(&path, agent_text(n, turns, reply)).expect("write");
            path.to_string_lossy().into_owned()
        })
        .collect()
}

fn agent_note(n: usize) -> Value {
    json!({"v": 1, "t": "note", "ts": 9, "text": format!("One more {n}")})
}

#[test]
fn forty_sessions_opened_with_the_apps_limits_stay_under_12_mb() {
    let this = "limits::forty_sessions_opened_with_the_apps_limits_stay_under_12_mb";
    if !in_a_process_of_its_own(this) {
        return;
    }
    limits::set(Limits::APP);
    let folder = Folder::new("app-sessions");
    let paths = sessions(&folder);
    let before = live_mb();
    for path in &paths {
        drop(conversation::read_shared(path));
    }
    let grew = live_mb() - before;
    let held = stored("sessions");
    println!("app: {held:?}, the heap grew {grew:.1} MB");
    assert!(held.bytes <= 12_000_000, "{held:?}");
    assert!(held.entries >= 6, "the last six stay: {held:?}");
    assert!(grew < 16.0, "the heap grew {grew:.1} MB");
}

#[test]
fn forty_sessions_opened_with_the_usual_limits_are_all_held() {
    let this = "limits::forty_sessions_opened_with_the_usual_limits_are_all_held";
    if !in_a_process_of_its_own(this) {
        return;
    }
    let folder = Folder::new("usual-sessions");
    for path in &sessions(&folder) {
        drop(conversation::read_shared(path));
    }
    let held = stored("sessions");
    println!("usual: {held:?}");
    assert_eq!(held.entries, SESSIONS, "{held:?}");
    assert!(
        held.bytes > 12_000_000 && held.bytes <= 48_000_000,
        "{held:?}"
    );
}

#[test]
fn the_last_six_long_sessions_are_not_read_again_with_the_apps_limits() {
    let this = "limits::the_last_six_long_sessions_are_not_read_again_with_the_apps_limits";
    if !in_a_process_of_its_own(this) {
        return;
    }
    limits::set(Limits::APP);
    let folder = Folder::new("six-long");
    let paths: Vec<String> = (0..10)
        .map(|n| write_session(&folder.0, &format!("s{n:02}"), 4_200_000))
        .collect();
    for path in &paths {
        drop(conversation::read_shared(path));
    }
    println!("ten long sessions read: {:?}", stored("sessions"));
    let before = parsed();
    for path in paths.iter().rev().take(6).rev() {
        drop(conversation::read_shared(path));
    }
    assert_eq!(parsed() - before, 0, "{:?}", stored("sessions"));
}

type Read = fn(&str) -> Arc<Conversation>;

type Make = fn(&Folder, &str, usize) -> String;

type Grow = fn(&str) -> u64;

fn claude_file(folder: &Folder, name: &str, bytes: usize) -> String {
    write_session(&folder.0, name, bytes as u64)
}

fn claude_more(path: &str) -> u64 {
    let size = || std::fs::metadata(path).expect("size").len();
    let before = size();
    append(path, 900_000);
    size() - before
}

fn codex_line(kind: &str, payload: Value) -> Value {
    json!({"timestamp": "2026-12-01T10:00:00.000Z", "type": kind, "payload": payload})
}

fn codex_said(n: usize, text: String) -> Value {
    codex_line(
        "response_item",
        json!({"type": "message", "role": "assistant", "id": format!("m{n}"),
               "content": [{"type": "output_text", "text": text}]}),
    )
}

fn codex_file(folder: &Folder, name: &str, bytes: usize) -> String {
    let meta = codex_line("session_meta", json!({"id": name, "cwd": "work"}));
    let lines: String = std::iter::once(meta)
        .chain((0..bytes / 2_000).map(|n| codex_said(n, words(n, 1_900))))
        .map(|line| format!("{line}\n"))
        .collect();
    let path = folder
        .0
        .join(format!("rollout-2026-12-01T10-00-00-{name}.jsonl"));
    std::fs::write(&path, lines).expect("write");
    path.to_string_lossy().into_owned()
}

fn codex_more(path: &str) -> u64 {
    add(path, &codex_said(900_000, "One more.".to_owned()))
}

fn agent_file(folder: &Folder, name: &str, bytes: usize) -> String {
    let path = folder.0.join(format!("{name}.jsonl"));
    std::fs::write(&path, agent_text(1, bytes / 5_000, 2_500)).expect("write");
    path.to_string_lossy().into_owned()
}

fn agent_more(path: &str) -> u64 {
    add(path, &agent_note(1))
}

#[test]
fn an_open_conversation_over_the_limit_is_not_read_again_from_its_start() {
    let this = "limits::an_open_conversation_over_the_limit_is_not_read_again_from_its_start";
    if !in_a_process_of_its_own(this) {
        return;
    }
    limits::set(Limits {
        session_tails: 1,
        session_bytes: 50_000,
        subagent_tails: 1,
        subagent_bytes: 50_000,
        codex_bytes: 50_000,
        joined_bytes: 50_000,
        agent_bytes: 50_000,
        ..Limits::USUAL
    });
    let kinds: [(&str, Read, Make, Grow); 4] = [
        (
            "sessions",
            conversation::read_shared,
            claude_file,
            claude_more,
        ),
        (
            "subagents",
            conversation::read_subagent_shared,
            claude_file,
            claude_more,
        ),
        ("codex", codex::read_shared, codex_file, codex_more),
        ("agent", agent::read_shared, agent_file, agent_more),
    ];
    let hold = Hold::default();
    for (kind, read, write, more) in kinds {
        let folder = Folder::new(&format!("open-{kind}"));
        let open = write(&folder, "open", 500_000);
        hold.set([open.clone()]);
        let first = read(&open);
        assert!(stored(kind).bytes > 50_000, "{kind}: {:?}", stored(kind));
        for n in 0..4 {
            drop(read(&write(&folder, &format!("other{n}"), 100_000)));
        }
        assert!(
            stored(kind).entries <= 3,
            "{kind}: others are dropped, {:?}",
            stored(kind)
        );
        let grew = more(&open);
        let before = parsed();
        let second = read(&open);
        assert_eq!(parsed() - before, grew, "{kind}: only the new line is read");
        assert!(second.items.len() >= first.items.len(), "{kind}");
    }
}

#[test]
fn an_open_continued_session_does_not_read_its_earlier_file_again() {
    let this = "limits::an_open_continued_session_does_not_read_its_earlier_file_again";
    if !in_a_process_of_its_own(this) {
        return;
    }
    limits::set(Limits {
        session_tails: 1,
        session_bytes: 50_000,
        joined_bytes: 50_000,
        ..Limits::USUAL
    });
    let folder = Folder::new("open-continued");
    let earlier = claude_file(&folder, "before", 500_000);
    add(
        &earlier,
        &json!({"type": "continued-in", "sessionId": "before", "continuedInSessionId": "after",
                "timestamp": "2026-12-20T10:00:00.000Z"}),
    );
    let title = json!({"type": "ai-title", "aiTitle": "Part", "sessionId": "after"});
    let open = folder.0.join("after.jsonl");
    std::fs::write(&open, format!("{title}\n")).expect("write");
    let open = open.to_string_lossy().into_owned();
    let hold = Hold::default();
    hold.set([open.clone()]);
    let first = conversation::read_shared(&open);
    assert!(!first.items.is_empty(), "the earlier messages are shown");
    for n in 0..4 {
        let other = claude_file(&folder, &format!("other{n}"), 100_000);
        drop(conversation::read_shared(&other));
    }
    let grew = add(&open, &title);
    let before = parsed();
    let second = conversation::read_shared(&open);
    assert_eq!(parsed() - before, grew, "only the new line is read");
    assert_eq!(second.items.len(), first.items.len());
}

#[test]
fn many_large_agent_conversations_stay_under_the_apps_limit() {
    let this = "limits::many_large_agent_conversations_stay_under_the_apps_limit";
    if !in_a_process_of_its_own(this) {
        return;
    }
    limits::set(Limits::APP);
    let folder = Folder::new("agents-app");
    let paths = agents(&folder, AGENTS, 60, 20_000);
    let before = live_mb();
    for path in &paths {
        drop(agent::read_shared(path));
    }
    let grew = live_mb() - before;
    let held = stored("agent");
    println!("agents, app: {held:?}, the heap grew {grew:.1} MB");
    assert!(held.bytes <= 8_000_000, "{held:?}");
    assert!(grew < 12.0, "the heap grew {grew:.1} MB");
}

#[test]
fn many_large_agent_conversations_stay_under_the_usual_limit() {
    let this = "limits::many_large_agent_conversations_stay_under_the_usual_limit";
    if !in_a_process_of_its_own(this) {
        return;
    }
    let folder = Folder::new("agents-usual");
    for path in &agents(&folder, AGENTS, 60, 20_000) {
        drop(agent::read_shared(path));
    }
    let held = stored("agent");
    println!("agents, usual: {held:?}");
    assert!(
        held.bytes > 8_000_000 && held.bytes <= 32_000_000,
        "{held:?}"
    );
}

#[test]
fn a_poll_over_thirty_agent_rows_reads_no_conversation_in_full_twice() {
    let this = "limits::a_poll_over_thirty_agent_rows_reads_no_conversation_in_full_twice";
    if !in_a_process_of_its_own(this) {
        return;
    }
    limits::set(Limits::APP);
    let folder = Folder::new("agents-poll");
    let paths = agents(&folder, AGENTS, 60, 20_000);
    let poll = || {
        for path in &paths {
            assert!(!agent::latest(path).items.is_empty());
        }
    };
    poll();
    let before = parsed();
    poll();
    assert_eq!(parsed() - before, 0, "an unchanged row is not read");
    let grew: u64 = paths.iter().map(|path| add(path, &agent_note(2))).sum();
    let before = parsed();
    poll();
    assert_eq!(parsed() - before, grew, "only the new lines are read");
    let (rows, whole) = (stored("agentRows"), stored("agent"));
    assert!(rows.bytes <= 8_000_000, "{rows:?}");
    assert_eq!(whole.entries, 0, "the notch holds no whole conversation");
}
