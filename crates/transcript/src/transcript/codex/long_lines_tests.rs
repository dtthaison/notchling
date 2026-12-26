use super::*;
use crate::sessions::testutil::TempDir;
use serde_json::json;
use std::io::Write;

const PICTURE: usize = 3_500_000;

fn event(word: &str) -> String {
    format!(
        "{{\"timestamp\":\"2026-12-26T07:00:00.000Z\",\"type\":\"event_msg\",\"payload\":{{\"type\":\"{word}\",\"turn_id\":\"t1\"}}}}\n"
    )
}

fn head() -> String {
    json!({"timestamp": "2026-12-26T07:00:00.000Z", "type": "session_meta",
           "payload": {"id": "long-1", "cwd": "/work/app"}})
    .to_string()
        + "\n"
}

fn item(payload: &serde_json::Value) -> String {
    format!("{{\"timestamp\":\"2026-12-26T07:00:01.000Z\",\"type\":\"response_item\",\"payload\":{payload}}}\n")
}

fn picture(size: usize) -> String {
    let url = format!("data:image/png;base64,{}", "A".repeat(size));
    item(&json!({"type": "function_call_output", "call_id": "c1",
                 "output": [{"type": "input_image", "image_url": url}]}))
}

fn tokens(input: u64) -> String {
    json!({"timestamp": "2026-12-26T07:00:02.000Z", "type": "event_msg",
           "payload": {"type": "token_count",
                       "info": {"last_token_usage": {"input_tokens": input, "output_tokens": 0}}}})
    .to_string()
        + "\n"
}

fn append(path: &str, text: &str) {
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open");
    file.write_all(text.as_bytes()).expect("append");
}

fn write(dir: &TempDir, name: &str, text: &str) -> String {
    dir.write(name, text).to_string_lossy().into_owned()
}

#[test]
fn a_turn_is_open_until_its_end_however_long_the_lines_after_its_start() {
    let dir = TempDir::new("long-open");
    let start = head() + &event("task_started") + &picture(PICTURE) + &picture(PICTURE);
    let path = write(&dir, "a.jsonl", &start);
    assert!(turn_open(&path), "two pictures after the start");
    assert_eq!(turn_end(&path), None);
    assert_eq!(ending(&path), Ending::Running);
    append(&path, &picture(PICTURE));
    assert!(turn_open(&path), "one more picture");
    append(&path, &(event("task_complete") + &picture(PICTURE)));
    assert!(!turn_open(&path), "the end came");
    assert_eq!(turn_end(&path), Some(TurnEnd::Complete));
    assert_eq!(ending(&path), Ending::Completed);
    append(&path, &(event("task_started") + &picture(PICTURE)));
    assert!(turn_open(&path), "the next turn");
    append(&path, &(event("turn_aborted") + &picture(PICTURE)));
    assert_eq!(turn_end(&path), Some(TurnEnd::Aborted));
    assert_eq!(ending(&path), Ending::Stopped);
}

#[test]
fn a_marker_cut_by_two_blocks_is_found() {
    let dir = TempDir::new("long-cut");
    let marker = event("task_started");
    let around = 64 * 1024 + 256 * 1024;
    for cut in 0..=marker.len() + 1 {
        let rest = picture(0).len();
        let text = head() + &marker + &picture(around - cut - rest);
        let path = write(&dir, &format!("{cut}.jsonl"), &text);
        assert!(turn_open(&path), "{cut}");
    }
}

#[test]
fn a_marker_inside_an_output_or_a_message_is_not_the_records_own() {
    let dir = TempDir::new("long-inside");
    let nested = item(&json!({"type": "mcp_tool_call_output", "call_id": "c2",
                              "output": {"events": [{"type": "task_complete"}], "type": "task_complete"}}));
    let quoted = item(&json!({"type": "message", "role": "assistant",
                              "content": [{"type": "output_text", "text": event("turn_aborted")}]}));
    let open = head() + &event("task_started") + &nested + &quoted;
    let path = write(&dir, "open.jsonl", &open);
    assert!(turn_open(&path), "no end of its own");
    assert_eq!(ending(&path), Ending::Running);
    let closed = open + &event("task_complete") + &nested.replace("task_complete", "task_started");
    let path = write(&dir, "closed.jsonl", &closed);
    assert!(!turn_open(&path), "no start of its own");
}

#[test]
fn a_file_that_shrank_or_was_replaced_is_searched_from_its_start_again() {
    let dir = TempDir::new("long-replaced");
    let long = head() + &event("task_started") + &picture(400_000);
    let path = write(&dir, "a.jsonl", &long);
    assert!(turn_open(&path));
    write(&dir, "a.jsonl", &head());
    assert!(!turn_open(&path), "it shrank and has no turn");
    let other = head() + &event("task_complete") + &picture(900_000);
    write(&dir, "a.jsonl", &other);
    assert!(!turn_open(&path), "it was written again, longer");
    assert_eq!(turn_end(&path), Some(TurnEnd::Complete));
    write(&dir, "b.jsonl", &(long + &picture(900_000)));
    std::fs::rename(dir.path("b.jsonl"), &path).expect("rename");
    assert!(turn_open(&path), "another file took its place");
}

#[test]
fn a_first_message_with_a_picture_still_names_the_session() {
    let dir = TempDir::new("long-title");
    let url = format!("data:image/png;base64,{}", "A".repeat(PICTURE));
    let message = item(&json!({"type": "message", "role": "user",
                               "content": [{"type": "input_image", "image_url": url},
                                           {"type": "input_text", "text": "Fix this screen\nplease"}]}));
    let path = write(
        &dir,
        "a.jsonl",
        &(head() + &event("task_started") + &message),
    );
    let meta = meta(&path).expect("meta");
    assert_eq!(meta.title.as_deref(), Some("Fix this screen"));
}

#[test]
fn the_context_and_the_last_step_are_read_past_a_picture() {
    let dir = TempDir::new("long-glance");
    let call = item(
        &json!({"type": "function_call", "name": "exec_command", "call_id": "c1",
                            "arguments": "{\"cmd\":\"cargo test\"}"}),
    );
    let text = head()
        + &event("task_started")
        + &tokens(1_200)
        + &call
        + &picture(PICTURE)
        + &picture(PICTURE);
    let path = write(&dir, "a.jsonl", &text);
    assert_eq!(context_tokens(&path), Some(1_200));
    let peeked = peek(&path, true).expect("read");
    assert_eq!(peeked.context, Some(1_200));
    let steps = |c: &Conversation| {
        c.items
            .iter()
            .any(|i| matches!(&i.kind, ItemKind::Tools(calls) if calls[0].title == "cargo test"))
    };
    assert!(peeked.recent.as_ref().is_some_and(steps));
    assert!(recent(&path).as_ref().is_some_and(steps));
}
