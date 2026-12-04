#![cfg(unix)]
use super::*;
use crate::provider::ToolCall;
use std::fs;

#[test]
fn reserves_output_and_switches_threshold_above_64k() {
    assert_eq!(reserve(2048), 512);
    assert_eq!(reserve(32_768), 8192);
    assert_eq!(reserve(131_072), 8192);
    assert_eq!(threshold(2048), 1076);
    assert_eq!(threshold(65_536), 40_141);
    assert_eq!(threshold(65_537), 45_876);
    assert_eq!(threshold(131_072), 98_304);
}

#[test]
fn estimates_bytes_until_usage_then_tracks_the_change_in_size() {
    let mut request = ChatRequest {
        messages: vec![Message::new(Role::User, "éééé")],
        ..ChatRequest::default()
    };
    let mut context = Context::default();
    assert_eq!(estimate(&request), 2);
    assert_eq!(context.used(estimate(&request)), 2);
    context.observe(2, 41);
    request
        .messages
        .push(Message::new(Role::Assistant, "12345678"));
    assert_eq!(context.used(estimate(&request)), 43);
    context.observe(4, 0);
    assert_eq!(context.used(estimate(&request)), 43);
    request.messages.remove(0);
    assert_eq!(context.used(estimate(&request)), 41);
    assert_eq!(context.used(0), 39);
    context.observe(10, 3);
    assert_eq!(context.used(0), 0);
}

#[test]
fn drops_only_old_results_and_reuses_full_spills() {
    let dir = tempfile::tempdir().unwrap();
    let existing = dir.path().join("existing.txt");
    fs::write(&existing, "full original output").unwrap();
    let mut context = Context::default();
    context.push_tool(
        Message::tool_result("old", "save all of this"),
        None,
        1,
        None,
        false,
    );
    context.push_tool(
        Message::tool_result("capped", "short excerpt"),
        None,
        1,
        Some(existing.display().to_string()),
        true,
    );
    context.push_tool(
        Message::tool_result("recent", "keep recent"),
        None,
        2,
        None,
        false,
    );
    context.push_tool(
        Message::tool_result("latest", "keep latest"),
        None,
        3,
        None,
        false,
    );
    context.push_tool(
        Message::tool_result("unsaved", "only excerpt left"),
        None,
        1,
        None,
        true,
    );
    context.drop_old_results(3, dir.path());
    let placeholder = &context.entries[0].message.content;
    let path = placeholder
        .strip_prefix("[output dropped; full output in ")
        .unwrap()
        .strip_suffix(']')
        .unwrap();
    assert_eq!(fs::read_to_string(path).unwrap(), "save all of this");
    assert_eq!(
        context.entries[1].message.content,
        format!("[output dropped; full output in {}]", existing.display())
    );
    assert_eq!(
        fs::read_to_string(existing).unwrap(),
        "full original output"
    );
    assert_eq!(context.entries[2].message.content, "keep recent");
    assert_eq!(context.entries[3].message.content, "keep latest");
    assert_eq!(context.entries[4].message.content, "only excerpt left");
    context.drop_old_results(3, dir.path());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
}

#[test]
fn a_spill_failure_keeps_the_original_result() {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("file");
    fs::write(&blocked, "already here").unwrap();
    let mut context = Context::default();
    context.push_tool(
        Message::tool_result("old", "full output"),
        None,
        1,
        None,
        false,
    );
    context.drop_old_results(3, &blocked);
    assert_eq!(context.entries[0].message.content, "full output");
}

#[test]
fn the_tail_keeps_a_tool_exchange_together() {
    let mut context = Context::default();
    context.push(Message::new(Role::System, ""), None, 0);
    context.push(
        Message::new(Role::User, &"a".repeat(10_000)),
        Some("u1".into()),
        1,
    );
    let mut assistant = Message::new(Role::Assistant, "");
    assistant.tool_calls.push(ToolCall {
        id: "call".into(),
        name: "Read".into(),
        raw_arguments: "{}".into(),
    });
    context.push(assistant, Some("a1-1".into()), 1);
    context.push_tool(
        Message::tool_result("call", &"b".repeat(1200)),
        Some("r1".into()),
        1,
        None,
        false,
    );
    context.push(
        Message::new(Role::Assistant, "done"),
        Some("a1-2".into()),
        1,
    );
    assert_eq!(tail_start(&context.entries, 4096), Some(2));
    assert_eq!(tail_start(&context.entries, 1024), Some(4));
    context.entries[3].id = None;
    assert_eq!(tail_start(&context.entries, 1024), Some(2));
}

#[test]
fn formats_the_context_meter() {
    assert_eq!(
        ContextUsage {
            used: 54_000,
            window: 131_072
        }
        .label(),
        "context 41% of 128k"
    );
    assert_eq!(
        ContextUsage {
            used: 9000,
            window: 8000
        }
        .label(),
        "context 112% of 8k"
    );
}
