use crate::common;

use common::*;
use notchling_engine::transcript::conversation::{self, model_id_in_confirmation};
use notchling_engine::transcript::model::*;
use notchling_engine::transcript::text::{collapse_pastes, split_pastes};

fn user(text: &str) -> ItemKind {
    ItemKind::User {
        text: text.into(),
        images: 0,
        merged: false,
        pastes: Vec::new(),
    }
}

fn merged_user(text: &str) -> ItemKind {
    ItemKind::User {
        text: text.into(),
        images: 0,
        merged: true,
        pastes: Vec::new(),
    }
}

fn users(c: &Conversation) -> Vec<ItemKind> {
    c.items
        .iter()
        .filter(|i| matches!(i.kind, ItemKind::User { .. }))
        .map(|i| i.kind.clone())
        .collect()
}

fn read_lines_as_file(lines: &[&str]) -> Conversation {
    let scratch = Scratch::new("queued");
    let path = scratch.write("q.jsonl", &(lines.join("\n") + "\n"));
    conversation::read(&s(&path))
}

#[test]
fn conversation_items() {
    let c = conversation::read(&s(&notchling_fixture("conversation.jsonl")));
    let kinds: Vec<&ItemKind> = c.items.iter().map(|i| &i.kind).collect();
    assert_eq!(kinds.len(), 8, "items: {kinds:?}");

    assert_eq!(*kinds[0], user("Fix the bug"));
    assert_eq!(
        *kinds[1],
        ItemKind::Thinking {
            seconds: 3.0,
            text: "Check the folder first.".into()
        }
    );
    assert_eq!(
        *kinds[2],
        ItemKind::Assistant {
            text: "Looking.".into()
        }
    );

    let ItemKind::Tools(calls) = kinds[3] else {
        panic!("expected tools, got {:?}", kinds[3])
    };
    assert_eq!(
        calls.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        ["Bash", "Edit"]
    );
    assert_eq!(calls[0].title, "List files");
    assert_eq!(calls[0].kind, ToolKind::Shell);
    assert!(calls[0].finished);
    assert_eq!(calls[0].output.as_deref(), Some("a.txt\nb.txt"));
    assert_eq!(calls[1].title, "Edited a.txt");
    assert_eq!(
        calls[1].output, None,
        "edits show their diff, not the tool's text"
    );
    assert_eq!(
        calls[1].diff.iter().map(|d| d.kind).collect::<Vec<_>>(),
        [
            DiffKind::Hunk,
            DiffKind::Context,
            DiffKind::Remove,
            DiffKind::Add
        ]
    );
    assert_eq!(calls[1].added(), 1);
    assert_eq!(calls[1].removed(), 1);

    assert_eq!(
        *kinds[4],
        ItemKind::Assistant {
            text: "Done.".into()
        }
    );
    assert_eq!(
        *kinds[5],
        ItemKind::TurnEnd {
            seconds: 12.0,
            model: Some("claude-opus-5-5".into())
        }
    );
    assert_eq!(
        *kinds[6],
        user("/cost"),
        "a local_command line shows as typed"
    );
    assert_eq!(
        *kinds[7],
        ItemKind::Notice {
            text: "Interrupted".into(),
            symbol: "stop.circle".into()
        }
    );
}

#[test]
fn conversation_facts() {
    let c = conversation::read(&s(&notchling_fixture("conversation.jsonl")));
    assert_eq!(c.facts.branch.as_deref(), Some("main"));
    assert_eq!(c.facts.model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(c.facts.turns, 1);
    assert_eq!(c.facts.commands, 1);
    assert_eq!(c.facts.files, ["/repo/a.txt"]);
    assert_eq!(
        c.facts.input_tokens,
        100 + 5 + 1,
        "a message's usage counts once though its lines repeat it"
    );
    assert_eq!(c.activity, None, "nothing is still running");
}

#[test]
fn missing_file_is_empty() {
    assert_eq!(
        conversation::read("/nonexistent/x.jsonl"),
        Conversation::default()
    );
}

#[test]
fn one_compaction_shows_once() {
    let compacted = ItemKind::Notice {
        text: "Conversation compacted".into(),
        symbol: "rectangle.compress.vertical".into(),
    };
    let c = conversation::read(&s(&notchling_fixture("compact.jsonl")));
    let kinds: Vec<ItemKind> = c.items.into_iter().map(|i| i.kind).collect();
    assert_eq!(
        kinds,
        [user("Before"), compacted.clone(), user("After"), compacted]
    );
}

#[test]
fn huge_token_counts_saturate_instead_of_overflowing() {
    let line = |id: &str, usage: &str| {
        format!(
            r#"{{"type":"assistant","timestamp":"2026-11-01T10:00:02.000Z","message":{{"id":"{id}","model":"m","content":[{{"type":"text","text":"hi"}}],"usage":{usage}}}}}"#
        )
    };
    let big = r#"{"input_tokens":18446744073709551615,"cache_read_input_tokens":10,"cache_creation_input_tokens":-3,"output_tokens":18446744073709551615}"#;
    let c = read_lines_as_file(&[&line("a", big), &line("b", big)]);
    assert_eq!(c.facts.input_tokens, u64::MAX);
    assert_eq!(c.facts.output_tokens, u64::MAX);
    assert_eq!(c.facts.context_tokens, u64::MAX);
}

#[test]
fn context_is_the_latest_request() {
    let c = conversation::read(&s(&notchling_fixture("conversation.jsonl")));
    assert_eq!(c.facts.context_tokens, 1 + 3);
    let c = conversation::read(&s(&notchling_fixture("compact.jsonl")));
    assert_eq!(c.facts.context_tokens, 28610);
}

#[test]
fn collapse_pastes_shortens_pasted_text() {
    assert_eq!(
        collapse_pastes("see <pasted_content id=\"1\">\na\nb\nc\n</pasted_content> ok"),
        "see [Pasted text +3 lines] ok"
    );
    assert_eq!(
        collapse_pastes("<pasted_content>one</pasted_content>"),
        "[Pasted text]"
    );
    assert_eq!(collapse_pastes("plain"), "plain");
}

#[test]
fn shell_commands_and_output() {
    let c = conversation::read(&s(&notchling_fixture("bash-mode.jsonl")));
    let kinds: Vec<ItemKind> = c.items.into_iter().map(|i| i.kind).collect();
    let out = |t: &str| ItemKind::CommandOutput { text: t.into() };
    assert_eq!(
        kinds,
        [
            user("! git branch"),
            out("  feat/x\n* main"),
            user("! ped"),
            out("(eval):1: command not found: ped"),
            user("! true"),
            out("green"),
        ]
    );
}

const USER: &str = r#"{"type":"user","message":{"role":"user","content":"Write a story."},"timestamp":"2026-11-04T04:26:51.000Z"}"#;

#[test]
fn effort_from_the_latest_reply() {
    let c = read_lines_as_file(&[
        USER,
        r#"{"type":"assistant","effort":"medium","message":{"id":"m1","model":"claude-opus-5-5","role":"assistant","content":[{"type":"text","text":"Once"}]},"timestamp":"2026-11-04T04:26:52.000Z"}"#,
        r#"{"type":"assistant","effort":"xhigh","message":{"id":"m2","model":"claude-opus-5-5","role":"assistant","content":[{"type":"text","text":"upon"}]},"timestamp":"2026-11-04T04:26:53.000Z"}"#,
    ]);
    assert_eq!(c.facts.effort.as_deref(), Some("xhigh"));
}

#[test]
fn pop_all_takes_the_queue_back() {
    let c = read_lines_as_file(&[
        USER,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-05T09:58:08.490Z","content":"Then say ONE"}"#,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-05T09:58:11.666Z","content":"And TWO"}"#,
        r#"{"type":"queue-operation","operation":"popAll","timestamp":"2026-11-05T09:58:13.059Z","content":"Then say ONE"}"#,
        r#"{"type":"queue-operation","operation":"popAll","timestamp":"2026-11-05T09:58:13.060Z","content":"And TWO"}"#,
    ]);
    assert!(c.queued.is_empty());
}

#[test]
fn enqueued_is_queued() {
    let c = read_lines_as_file(&[
        USER,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-04T04:27:12.000Z","content":"After the story, say fifth."}"#,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-04T04:27:13.000Z","content":"<task-notification> <task-id>b1</task-id></task-notification>"}"#,
    ]);
    assert_eq!(c.queued, ["After the story, say fifth."]);
    assert_eq!(c.items.len(), 1);
}

#[test]
fn absorbed_mid_turn_shows_as_your_message() {
    let c = read_lines_as_file(&[
        USER,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-04T04:14:02.751Z","content":"support /model"}"#,
        r#"{"type":"queue-operation","operation":"remove","timestamp":"2026-11-04T04:15:26.108Z","content":"support /model","reason":"absorbed_mid_turn"}"#,
        r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"support /model","commandMode":"prompt","origin":{"kind":"human"},"humanTurn":true},"timestamp":"2026-11-04T04:14:02.641Z"}"#,
        r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"<task-notification>done</task-notification>","commandMode":"task-notification"},"timestamp":"2026-11-04T04:14:03.000Z"}"#,
    ]);
    assert!(c.queued.is_empty());
    assert_eq!(
        c.items.last().map(|i| i.kind.clone()),
        Some(user("support /model"))
    );
    assert_eq!(c.items.len(), 2);
}

#[test]
fn dequeued_leaves_the_queue() {
    let c = read_lines_as_file(&[
        USER,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-04T04:27:12.000Z","content":"fifth"}"#,
        r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-04T04:27:32.000Z"}"#,
        r#"{"type":"user","message":{"role":"user","content":"fifth"},"timestamp":"2026-11-04T04:27:32.100Z"}"#,
    ]);
    assert!(c.queued.is_empty());
    assert_eq!(c.items.last().map(|i| i.kind.clone()), Some(user("fifth")));
}

#[test]
fn a_dequeue_is_the_entry_the_next_user_line_names() {
    let c = read_lines_as_file(&[
        USER,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-11T16:15:12.489Z","content":"<task-notification>\n<task-id>bx58scrt5</task-id>\n</task-notification>"}"#,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-11T16:15:15.163Z","content":"<task-notification>\n<task-id>bphsofi5u</task-id>\n</task-notification>"}"#,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-11T16:15:17.136Z","content":"<task-notification>\n<task-id>ac4a89276a567d6e4</task-id>\n</task-notification>"}"#,
        r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-11T16:15:17.138Z"}"#,
        r#"{"type":"user","message":{"role":"user","content":"<task-notification>\n<task-id>ac4a89276a567d6e4</task-id>\n</task-notification>"},"timestamp":"2026-11-11T16:15:17.142Z"}"#,
        r#"{"type":"queue-operation","operation":"remove","timestamp":"2026-11-11T16:15:17.151Z","content":"<task-notification>\n<task-id>bx58scrt5</task-id>\n</task-notification>"}"#,
        r#"{"type":"queue-operation","operation":"remove","timestamp":"2026-11-11T16:15:17.151Z","content":"<task-notification>\n<task-id>bphsofi5u</task-id>\n</task-notification>"}"#,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-11T17:02:07.716Z","content":"do we have any way to make the movie correctly"}"#,
        r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-11T17:02:08.847Z"}"#,
        r#"{"type":"system","subtype":"turn_duration","durationMs":2531659,"timestamp":"2026-11-11T17:02:08.836Z"}"#,
        r#"{"type":"user","message":{"role":"user","content":"do we have any way to make the movie correctly"},"timestamp":"2026-11-11T17:02:08.900Z"}"#,
    ]);
    assert_eq!(c.queued, Vec::<String>::new());
}

#[test]
fn a_dequeue_with_no_user_line_naming_another_takes_the_oldest() {
    let c = read_lines_as_file(&[
        USER,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-04T04:27:12.000Z","content":"first"}"#,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-04T04:27:13.000Z","content":"second"}"#,
        r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-04T04:27:32.000Z"}"#,
        r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]},"timestamp":"2026-11-04T04:27:33.000Z"}"#,
    ]);
    assert_eq!(c.queued, ["second"]);
}

#[test]
fn message_starting_with_a_paste_shows() {
    let c = read_lines_as_file(&[
        r#"{"type":"user","message":{"role":"user","content":"<pasted_content id=\"a1\">x\ny</pasted_content> fix this"},"timestamp":"2026-11-04T04:00:00.000Z"}"#,
    ]);
    let kinds: Vec<ItemKind> = c.items.into_iter().map(|i| i.kind).collect();
    assert_eq!(
        kinds,
        [ItemKind::User {
            text: "[Pasted text +2 lines] fix this".into(),
            images: 0,
            merged: false,
            pastes: vec!["x\ny".into()],
        }]
    );
}

#[test]
fn model_id_from_confirmation() {
    let id = model_id_in_confirmation;
    assert_eq!(
        id("Set model to `Sonnet 5.5` and saved as your default for new sessions").as_deref(),
        Some("claude-sonnet-5-5")
    );
    assert_eq!(
        id("<local-command-stdout>Kept model as `Opus 5.5`</local-command-stdout>").as_deref(),
        Some("claude-opus-5-5")
    );
    assert_eq!(id("Set model to `Default (recommended)`"), None);
    assert_eq!(id("Something else"), None);
}

#[test]
fn model_confirmation_sets_the_header_model_at_once() {
    let c = read_lines_as_file(&[
        r#"{"type":"system","subtype":"local_command","timestamp":"2026-11-04T04:00:00.000Z","content":"<local-command-stdout>Set model to `Sonnet 5.5`</local-command-stdout>"}"#,
    ]);
    assert_eq!(c.facts.model.as_deref(), Some("claude-sonnet-5-5"));
}

#[test]
fn conversation_append_matches_a_fresh_read() {
    let scratch = Scratch::new("incr");
    let path = scratch.write("chat.jsonl", "");
    for line in lines_of(&notchling_fixture("conversation.jsonl")) {
        let mid = line
            .char_indices()
            .nth(line.chars().count() / 2)
            .map(|(i, _)| i)
            .unwrap_or(0);
        scratch.append("chat.jsonl", &line[..mid]);
        let _ = conversation::read(&s(&path));
        scratch.append("chat.jsonl", &format!("{}\n", &line[mid..]));
        let fresh = scratch.path(&format!("fresh-{}.jsonl", line.len()));
        std::fs::copy(&path, &fresh).expect("copy");
        assert_eq!(
            conversation::read(&s(&path)),
            conversation::read(&s(&fresh)),
            "after: {}",
            &line[..line.len().min(60)]
        );
    }
    assert_eq!(conversation::read(&s(&path)).items.len(), 8);
}

#[test]
fn long_sessions_keep_the_last_500_items() {
    let scratch = Scratch::new("long");
    let path = scratch.write("long.jsonl", "");
    let mut text = String::new();
    for i in 0..1300 {
        text += &format!(r#"{{"type":"user","message":{{"content":"prompt {i}"}}}}"#);
        text += "\n";
        text += &format!(
            r#"{{"type":"assistant","message":{{"id":"m{i}","content":[{{"type":"tool_use","id":"t{i}","name":"Bash","input":{{"command":"ls"}}}}]}}}}"#
        );
        text += "\n";
        text += &format!(
            r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"t{i}","content":"ok {i}"}}]}}}}"#
        );
        text += "\n";
        if i % 100 == 99 {
            scratch.append("long.jsonl", &text);
            text.clear();
            let _ = conversation::read(&s(&path));
        }
    }
    let c = conversation::read(&s(&path));
    assert_eq!(c.items.len(), 500);
    let ItemKind::Tools(calls) = &c.items.last().expect("last").kind else {
        panic!("last item is not tools")
    };
    assert_eq!(
        calls[0].output.as_deref(),
        Some("ok 1299"),
        "results still land on their calls after older items were dropped"
    );
    assert_eq!(c.facts.commands, 1300);
}

#[test]
fn background_shell_launch_lands_in_the_conversation() {
    let c = read_lines_as_file(&[
        r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"sleep 9","description":"Wait"}}]},"timestamp":"2026-11-04T04:00:00.000Z"}"#,
        r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"Command running in background with ID: bj5rd6y90. Output is being written to: /private/tmp/x/bj5rd6y90.output. You will be notified."}]},"timestamp":"2026-11-04T04:00:01.000Z"}"#,
    ]);
    assert_eq!(c.shells.len(), 1);
    assert_eq!(c.shells[0].id, "bj5rd6y90");
    assert_eq!(c.shells[0].command, "sleep 9");
    assert_eq!(c.shells[0].title, "Wait");
    assert_eq!(c.shells[0].output_path, "/private/tmp/x/bj5rd6y90.output");
    assert!(c.shells[0].started.is_some());
}

#[test]
fn tasks_follow_create_and_update_results() {
    let c = read_lines_as_file(&[
        r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"TaskCreate","input":{"subject":"Port it"}}]}}"#,
        r#"{"type":"user","toolUseResult":{"task":{"id":"1","subject":"Port it"}},"message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}"#,
        r#"{"type":"assistant","message":{"id":"m2","content":[{"type":"tool_use","id":"t2","name":"TaskUpdate","input":{"taskId":"1","status":"in_progress"}}]}}"#,
        r#"{"type":"user","toolUseResult":{"taskId":"1","statusChange":{"from":"pending","to":"in_progress"}},"message":{"content":[{"type":"tool_result","tool_use_id":"t2","content":"ok"}]}}"#,
    ]);
    assert_eq!(
        c.tasks,
        [TaskEntry {
            id: "1".into(),
            subject: "Port it".into(),
            status: TaskStatus::InProgress
        }]
    );
}

#[test]
fn todo_write_replaces_the_task_list() {
    let c = read_lines_as_file(&[
        r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"TodoWrite","input":{"todos":[{"content":"a","status":"completed"},{"content":"b","status":"in_progress"}]}}]}}"#,
    ]);
    assert_eq!(c.tasks.len(), 2);
    assert_eq!(c.tasks[0].status, TaskStatus::Completed);
    assert_eq!(c.tasks[1].subject, "b");
    assert_eq!(c.activity.as_deref(), Some("Updated the task list"));
}

#[test]
fn write_results_show_created_files_as_added_lines() {
    let c = read_lines_as_file(&[
        r#"{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Write","input":{"file_path":"/p/new.md","content":"one\ntwo"}}]}}"#,
        r#"{"type":"user","toolUseResult":{"type":"create","content":"one\ntwo"},"message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"created"}]}}"#,
    ]);
    let ItemKind::Tools(calls) = &c.items[0].kind else {
        panic!("tools")
    };
    assert_eq!(calls[0].title, "Created new.md");
    assert_eq!(calls[0].output, None);
    assert_eq!(
        calls[0].diff,
        [
            DiffLine {
                kind: DiffKind::Add,
                text: "one".into(),
                number: Some(1)
            },
            DiffLine {
                kind: DiffKind::Add,
                text: "two".into(),
                number: Some(2)
            },
        ]
    );
}

#[test]
fn merged_prompt_is_marked() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/queue/merged.jsonl");
    let c = conversation::read(&s(&path));
    assert_eq!(
        users(&c),
        [
            user("Check the repo"),
            merged_user("check the logs\nthen run tests"),
            merged_user("ok\nok"),
            user("one alone"),
        ]
    );
    assert!(c.queued.is_empty());
}

#[test]
fn merged_attachment_is_marked() {
    let c = read_lines_as_file(&[
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-15T10:00:10.000Z","content":"first"}"#,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-15T10:00:10.100Z","content":"second"}"#,
        r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-15T10:00:12.500Z"}"#,
        r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-15T10:00:12.500Z"}"#,
        r#"{"type":"attachment","attachment":{"type":"queued_command","prompt":"first\nsecond","commandMode":"prompt"},"timestamp":"2026-11-15T10:00:12.600Z"}"#,
    ]);
    assert_eq!(users(&c), [merged_user("first\nsecond")]);
}

#[test]
fn single_dequeue_is_not_merged() {
    let c = read_lines_as_file(&[
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-15T10:00:10.000Z","content":"first"}"#,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-15T10:00:10.100Z","content":"second"}"#,
        r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-15T10:00:12.500Z"}"#,
        r#"{"type":"user","message":{"role":"user","content":"first\nsecond"},"timestamp":"2026-11-15T10:00:12.600Z"}"#,
    ]);
    assert_eq!(users(&c), [user("first\nsecond")]);
}

const ENQUEUE_TWO: [&str; 2] = [
    r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-15T10:00:10.000Z","content":"first"}"#,
    r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-15T10:00:10.100Z","content":"second"}"#,
];

const DEQUEUE_TWO: [&str; 2] = [
    r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-15T10:00:12.500Z"}"#,
    r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-15T10:00:12.500Z"}"#,
];

const TYPED_JOINED: &str = r#"{"type":"user","message":{"role":"user","content":"first\nsecond"},"timestamp":"2026-11-15T10:05:00.000Z"}"#;

fn after_a_batch(between: &[&str]) -> Vec<ItemKind> {
    let mut lines: Vec<&str> = ENQUEUE_TWO.to_vec();
    lines.extend(DEQUEUE_TWO);
    lines.extend(between);
    lines.push(TYPED_JOINED);
    users(&read_lines_as_file(&lines))
}

#[test]
fn a_batch_does_not_outlive_an_assistant_line() {
    let assistant = r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-5-5","role":"assistant","content":[{"type":"text","text":"Working."}]},"timestamp":"2026-11-15T10:00:13.000Z"}"#;
    assert_eq!(after_a_batch(&[assistant]), [user("first\nsecond")]);
}

#[test]
fn a_batch_does_not_outlive_a_tool_result_line() {
    let result = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]},"timestamp":"2026-11-15T10:00:13.000Z"}"#;
    assert_eq!(after_a_batch(&[result]), [user("first\nsecond")]);
}

#[test]
fn a_batch_does_not_outlive_a_meta_user_line() {
    let meta = r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"Caveat: local command output"},"timestamp":"2026-11-15T10:00:13.000Z"}"#;
    assert_eq!(after_a_batch(&[meta]), [user("first\nsecond")]);
}

fn big_assistant() -> String {
    let pad = "x".repeat(450_000);
    format!(
        r#"{{"type":"assistant","message":{{"id":"m9","model":"claude-opus-5-5","role":"assistant","content":[{{"type":"text","text":"{pad}"}}]}},"timestamp":"2026-11-15T10:00:13.000Z"}}"#
    )
}

fn big_tool_result() -> String {
    let pad = "x".repeat(450_000);
    format!(
        r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"t1","content":"{pad}"}}]}},"timestamp":"2026-11-15T10:00:13.000Z"}}"#
    )
}

#[test]
fn a_batch_does_not_outlive_an_oversized_tool_result_line() {
    let big = big_tool_result();
    assert_eq!(after_a_batch(&[&big]), [user("first\nsecond")]);
}

#[test]
fn a_batch_does_not_outlive_an_oversized_assistant_line() {
    let big = big_assistant();
    assert_eq!(after_a_batch(&[&big]), [user("first\nsecond")]);
}

#[test]
fn a_whole_oversized_line_handed_to_the_parser_ends_the_batch_too() {
    let mut parser = conversation::Parser::new();
    for line in ENQUEUE_TWO.iter().chain(DEQUEUE_TWO.iter()) {
        parser.consume(line.as_bytes());
    }
    parser.consume(big_tool_result().as_bytes());
    parser.consume(TYPED_JOINED.as_bytes());
    assert_eq!(users(&parser.conversation()), [user("first\nsecond")]);
}

#[test]
fn an_oversized_system_line_leaves_the_batch_alone() {
    let pad = "x".repeat(450_000);
    let big = format!(
        r#"{{"type":"system","subtype":"stop_hook_summary","content":"{pad}","timestamp":"2026-11-15T10:00:12.550Z"}}"#
    );
    assert_eq!(after_a_batch(&[&big]), [merged_user("first\nsecond")]);
}

#[test]
fn an_oversized_line_of_a_subagent_leaves_the_batch_alone() {
    let pad = "x".repeat(450_000);
    let big = format!(
        r#"{{"isSidechain":true,"type":"assistant","message":{{"id":"m9","role":"assistant","content":[{{"type":"text","text":"{pad}"}}]}},"timestamp":"2026-11-15T10:00:12.550Z"}}"#
    );
    assert_eq!(after_a_batch(&[&big]), [merged_user("first\nsecond")]);
}

#[test]
fn system_attachment_and_progress_lines_leave_the_batch_alone() {
    let between = [
        r#"{"type":"system","subtype":"stop_hook_summary","timestamp":"2026-11-15T10:00:12.550Z"}"#,
        r#"{"type":"attachment","attachment":{"type":"token_usage","used":1000,"total":200000},"timestamp":"2026-11-15T10:00:12.560Z"}"#,
        r#"{"type":"progress","data":{"type":"hook_progress"},"timestamp":"2026-11-15T10:00:12.570Z"}"#,
    ];
    assert_eq!(after_a_batch(&between), [merged_user("first\nsecond")]);
}

#[test]
fn two_dequeues_with_another_line_are_not_merged() {
    let c = read_lines_as_file(&[
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-15T10:00:10.000Z","content":"first"}"#,
        r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-11-15T10:00:10.100Z","content":"second"}"#,
        r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-15T10:00:12.500Z"}"#,
        r#"{"type":"queue-operation","operation":"dequeue","timestamp":"2026-11-15T10:00:12.500Z"}"#,
        r#"{"type":"user","message":{"role":"user","content":"something else"},"timestamp":"2026-11-15T10:00:12.600Z"}"#,
    ]);
    assert_eq!(users(&c), [user("something else")]);
}

#[test]
fn split_pastes_keeps_each_body_in_order() {
    let (text, bodies) = split_pastes(
        "a <pasted_content id=\"1\">\nx\ny\n</pasted_content id=\"1\"> b <pasted_content id=\"2\">one</pasted_content> c",
    );
    assert_eq!(text, "a [Pasted text +2 lines] b [Pasted text] c");
    assert_eq!(bodies, ["x\ny", "one"]);
    assert_eq!(split_pastes("plain"), ("plain".to_string(), Vec::new()));
}

#[test]
fn a_message_with_two_pastes_keeps_both_bodies() {
    let c = read_lines_as_file(&[
        r#"{"type":"user","message":{"role":"user","content":"look <pasted_content id=\"a1\">\nrow a\nrow b\n</pasted_content> then <pasted_content id=\"a2\">\nq\nr\ns\n</pasted_content> thanks"},"timestamp":"2026-11-04T04:00:00.000Z"}"#,
    ]);
    let kinds: Vec<ItemKind> = c.items.into_iter().map(|i| i.kind).collect();
    assert_eq!(
        kinds,
        [ItemKind::User {
            text: "look [Pasted text +2 lines] then [Pasted text +3 lines] thanks".into(),
            images: 0,
            merged: false,
            pastes: vec!["row a\nrow b".into(), "q\nr\ns".into()],
        }]
    );
}
