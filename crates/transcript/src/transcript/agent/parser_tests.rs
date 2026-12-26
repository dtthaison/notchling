use super::*;

const GOLDEN: &str = include_str!(
    "../../../../engine/tests/fixtures/conformance/notchling/sessions/2026/12/05/5a1b0001-0000-4000-8000-000000000001.jsonl"
);

fn tools(c: &Conversation) -> Vec<&ToolCall> {
    c.items
        .iter()
        .filter_map(|i| match &i.kind {
            ItemKind::Tools(calls) => Some(calls.iter()),
            _ => None,
        })
        .flatten()
        .collect()
}

#[test]
fn the_golden_transcript_reads_as_a_conversation() {
    let c = parse(GOLDEN);
    let kinds: Vec<&str> = c
        .items
        .iter()
        .map(|i| match &i.kind {
            ItemKind::User { .. } => "user",
            ItemKind::Assistant { .. } => "assistant",
            ItemKind::Thinking { .. } => "thinking",
            ItemKind::Tools(_) => "tools",
            ItemKind::TurnEnd { .. } => "end",
            ItemKind::Notice { .. } => "notice",
            ItemKind::CommandOutput { .. } => "output",
        })
        .collect();
    assert_eq!(
        kinds,
        [
            "user",
            "thinking",
            "assistant",
            "tools",
            "notice",
            "notice",
            "assistant",
            "end"
        ]
    );
    assert_eq!(
        c.items[0].kind,
        ItemKind::user("Fix the failing test in the parser\nthen run the suite")
    );
    assert_eq!(c.items[0].date, Some(1_796_420_001.0));
    assert!(
        matches!(&c.items[1].kind, ItemKind::Thinking { text, .. } if text == "Look at the test first.")
    );
    assert_eq!(
        c.items[2].kind,
        ItemKind::Assistant {
            text: "I will read the test.".into()
        }
    );
    assert_eq!(
        c.items[4].kind,
        ItemKind::notice("The endpoint was slow; retried.", "info.circle")
    );
    assert_eq!(
        c.items[5].kind,
        ItemKind::notice("Conversation compacted", "rectangle.compress.vertical")
    );
    match &c.items[7].kind {
        ItemKind::TurnEnd { seconds, model } => {
            assert!((seconds - 8.992).abs() < 1e-6, "{seconds}");
            assert_eq!(model.as_deref(), Some("qwen3.5-9b"));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn tool_calls_use_claude_codes_names_and_get_their_results() {
    let c = parse(GOLDEN);
    let calls = tools(&c);
    assert_eq!(calls.len(), 3);
    let read = calls[0];
    assert_eq!((read.name.as_str(), read.kind), ("Read", ToolKind::Read));
    assert_eq!(read.title, "Read parser_test.rs");
    assert!(read.finished && !read.is_error);
    assert_eq!(read.output.as_deref(), Some("fn parses() {}"));
    let edit = calls[1];
    assert_eq!((edit.name.as_str(), edit.kind), ("Edit", ToolKind::Edit));
    assert_eq!(edit.title, "Edited parser.rs");
    assert!(edit.finished);
    assert_eq!(edit.output, None);
    let diff: Vec<(DiffKind, &str)> = edit
        .diff
        .iter()
        .map(|d| (d.kind, d.text.as_str()))
        .collect();
    assert_eq!(
        diff,
        [
            (DiffKind::Remove, "a"),
            (DiffKind::Remove, "b"),
            (DiffKind::Add, "a"),
            (DiffKind::Add, "c")
        ]
    );
    let bash = calls[2];
    assert_eq!((bash.name.as_str(), bash.kind), ("Bash", ToolKind::Shell));
    assert_eq!(bash.title, "Run the suite");
    assert_eq!(bash.input, "cargo test");
    assert!(bash.finished && bash.is_error);
    assert_eq!(
        bash.output.as_deref(),
        Some("test result: FAILED. 1 failed")
    );
}

#[test]
fn usage_keeps_tokens_and_the_window() {
    let f = parse(GOLDEN).facts;
    assert_eq!(f.input_tokens, 4_600);
    assert_eq!(f.output_tokens, 170);
    assert_eq!(f.cached_tokens, 2_400);
    assert_eq!(f.context_tokens, 2_240);
    assert_eq!(f.context_window, 32_768);
    assert_eq!(f.turns, 1);
    assert_eq!(f.commands, 1);
    assert_eq!(f.model.as_deref(), Some("qwen3.5-9b"));
    assert_eq!(f.files, ["/work/demo/parser.rs"]);
}

#[test]
fn a_queued_message_waits_until_a_user_or_dropped_line_names_it() {
    let c = parse(GOLDEN);
    assert_eq!(c.queued, ["and update the changelog"]);
    let user = r#"{"v":1,"t":"user","ts":1,"id":"q1","text":"and update the changelog","source":"notchling"}"#;
    let c = parse(&format!("{GOLDEN}{user}\n"));
    assert!(c.queued.is_empty());
    assert!(matches!(
        &c.items.last().map(|i| &i.kind),
        Some(ItemKind::User { text, .. }) if text == "and update the changelog"
    ));
    let dropped = r#"{"v":1,"t":"dropped","ts":1,"id":"q1","reason":"taken_back"}"#;
    let c = parse(&format!("{GOLDEN}{dropped}\n"));
    assert!(c.queued.is_empty());
}

#[test]
fn unknown_kinds_and_broken_lines_are_skipped() {
    let plain = r#"{"v":1,"t":"user","ts":1000,"id":"u1","text":"hi","source":"terminal"}"#;
    let noisy = format!(
        "{}\n{}\n{}\n{}\n[1,2]\n\n{}\n",
        r#"{"v":1,"t":"hologram","ts":5,"x":1}"#,
        plain,
        "not json at all",
        r#"{"v":1,"ts":5}"#,
        r#"{"v":1,"t":"tool_result","ts":6,"call":"nobody","content":[],"error":false,"ms":0}"#
    );
    assert_eq!(parse(&noisy).items, parse(&format!("{plain}\n")).items);
    assert_eq!(parse(&noisy).items.len(), 1);
}

#[test]
fn an_open_turn_shows_the_running_call_and_a_failed_turn_says_so() {
    let open = [
        r#"{"v":1,"t":"turn_start","ts":1000,"turn":1,"model":"m"}"#,
        r#"{"v":1,"t":"assistant","ts":2000,"id":"a1","turn":1,"blocks":[{"type":"tool_use","id":"c1","name":"Bash","input":{"command":"sleep 9"}}]}"#,
    ]
    .join("\n");
    let c = parse(&open);
    assert_eq!(c.turn_start, Some(1.0));
    assert_eq!(c.activity.as_deref(), Some("Ran sleep 9"));
    let failed = format!(
        "{open}\n{}",
        r#"{"v":1,"t":"turn_end","ts":3000,"turn":1,"reason":"error","error":"The endpoint refused the request."}"#
    );
    let c = parse(&failed);
    assert_eq!(c.turn_start, None);
    assert_eq!(c.activity, None);
    assert!(matches!(
        &c.items.last().map(|i| &i.kind),
        Some(ItemKind::Notice { text, .. }) if text == "The endpoint refused the request."
    ));
    assert!(!tools(&c)[0].finished);
}

#[test]
fn todos_and_questions_get_their_own_rows() {
    let text = [
        r#"{"v":1,"t":"assistant","ts":1,"id":"a1","turn":1,"blocks":[{"type":"tool_use","id":"t1","name":"TodoWrite","input":{"todos":[{"content":"one","status":"completed"},{"content":"two","status":"in_progress"}]}},{"type":"tool_use","id":"t2","name":"Ask","input":{"question":"Which branch?","options":null}}]}"#,
    ]
    .join("\n");
    let c = parse(&text);
    assert_eq!(c.tasks.len(), 2);
    assert_eq!(c.tasks[1].status, TaskStatus::InProgress);
    let calls = tools(&c);
    assert_eq!(calls[1].kind, ToolKind::Ask);
    assert_eq!(calls[1].title, "Asked you: Which branch?");
}

#[test]
fn a_question_with_line_breaks_and_a_skill_have_whole_titles_on_one_line() {
    let text = r#"{"v":1,"t":"assistant","ts":1,"id":"a1","turn":1,"blocks":[{"type":"tool_use","id":"t1","name":"Ask","input":{"question":"I need a login. Can you give me:\n\n1. a name\n2. a key"}},{"type":"tool_use","id":"t2","name":"Skill","input":{"name":"notchling-vault","args":"find it"}},{"type":"tool_use","id":"t3","name":"Bash","input":{"command":"cd /tmp\nls"}}]}"#;
    let c = parse(text);
    let calls = tools(&c);
    let titles: Vec<&str> = calls.iter().map(|call| call.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Asked you: I need a login. Can you give me: 1. a name 2. a key",
            "Used the notchling-vault skill",
            "Ran cd /tmp ls",
        ]
    );
}

#[test]
fn the_file_reader_follows_a_growing_transcript() {
    let dir = crate::sessions::testutil::TempDir::new("agent-read");
    let path = dir.write("s.jsonl", GOLDEN);
    let first = read(&path.to_string_lossy());
    assert_eq!(first.items.len(), 8);
    let more = format!(
        "{GOLDEN}{}\n",
        r#"{"v":1,"t":"user","ts":1796420020000,"id":"u2","text":"thanks","source":"terminal"}"#
    );
    std::fs::write(&path, more).unwrap();
    let second = read(&path.to_string_lossy());
    assert_eq!(second.items.len(), 9);
}

#[test]
fn the_head_gives_the_session_its_name_and_folder() {
    let dir = crate::sessions::testutil::TempDir::new("agent-meta");
    let path = dir.write("s.jsonl", GOLDEN);
    let meta = meta(&path.to_string_lossy()).expect("meta");
    assert_eq!(meta.id, "5a1b0001-0000-4000-8000-000000000001");
    assert_eq!(meta.cwd, "/work/demo");
    assert_eq!(meta.endpoint, "local-qwen");
    assert_eq!(meta.model, "qwen3.5-9b");
    assert_eq!(meta.mode, "ask");
    assert_eq!(meta.started, 1_796_420_000_000);
    assert_eq!(
        meta.first_prompt.as_deref(),
        Some("Fix the failing test in the parser")
    );
    let none = dir.write("empty.jsonl", "not a transcript\n");
    assert_eq!(super::meta(&none.to_string_lossy()), None);
}

#[test]
fn a_title_is_the_first_line_cut_to_eighty_characters() {
    assert_eq!(title_of("\n  hello \nworld"), "hello");
    let long = "é".repeat(120);
    let title = title_of(&long);
    assert_eq!(title.chars().count(), 80);
    assert!(title.ends_with('…'));
}

#[test]
fn mailbox_lines_read_as_queued_steered_dropped_and_retuned() {
    let lines = [
        r#"{"v":1,"t":"meta","ts":1,"id":"s","cwd":"/w","endpoint":"e","api":"openai","model":"m1","mode":"ask","network":false,"sandbox":"none","toolCalls":"auto","profile":"full","agent":"1"}"#,
        r#"{"v":1,"t":"user","ts":2,"id":"u1","text":"start","source":"notchling","outbox":"o1"}"#,
        r#"{"v":1,"t":"turn_start","ts":3,"turn":1,"model":"m1"}"#,
        r#"{"v":1,"t":"queued","ts":4,"id":"q1","text":"later","delivery":"queue","source":"notchling","outbox":"o2"}"#,
        r#"{"v":1,"t":"queued","ts":5,"id":"q2","text":"now","delivery":"steer","source":"notchling","outbox":"o3"}"#,
        r#"{"v":1,"t":"queued","ts":6,"id":"q3","text":"oops","delivery":"queue","source":"notchling"}"#,
        r#"{"v":1,"t":"dropped","ts":7,"id":"q3","reason":"taken_back"}"#,
        r#"{"v":1,"t":"config","ts":8,"model":"m2","mode":"plan","effort":"low"}"#,
    ];
    let c = parse(&format!("{}\n", lines.join("\n")));
    assert_eq!(c.queued, ["later", "now"]);
    assert_eq!(c.facts.model.as_deref(), Some("m2"));
    assert_eq!(c.facts.mode.as_deref(), Some("plan"));
    assert_eq!(c.facts.effort.as_deref(), Some("low"));
    let steer =
        r#"{"v":1,"t":"user","ts":9,"id":"q2","text":"now","source":"notchling","outbox":"o3"}"#;
    let c = parse(&format!("{}\n{steer}\n", lines.join("\n")));
    assert_eq!(c.queued, ["later"]);
    assert!(matches!(
        &c.items.last().map(|i| &i.kind),
        Some(ItemKind::User { text, .. }) if text == "now"
    ));
}

#[test]
fn an_unanswered_prompt_reads_as_not_run_rather_than_denied() {
    for reason in [
        "Nobody answered this, so it wasn't run.",
        "Nobody answered in time, so this wasn't run.",
    ] {
        let line = serde_json::json!({"t": "permission", "ts": 1, "call": "c1", "tool": "Bash",
            "state": "unanswered", "by": "terminal", "reason": reason});
        let c = parse(&line.to_string());
        let said: Vec<&str> = c
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                ItemKind::Notice { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(said, [format!("Bash: {reason}")]);
    }
}
