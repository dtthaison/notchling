use super::conversation::analyze_conversation;
use super::engine::{GitSnapshot, VizEngine};
use super::facts::TranscriptFacts;
use crate::bridge::model::{Control, Session, SessionState};
use crate::sessions::testutil::TempDir;
use crate::transcript::acp::Transcript;
use crate::transcript::model::{Conversation, SessionFacts};
use crate::transcript::{agent, codex};
use notchling_protocol::generated as wire;
use serde_json::{json, Value};

const NOW: f64 = 1_793_541_465.0;
const PROMPT_AT: f64 = 1_793_541_400.0;

fn engine() -> VizEngine {
    VizEngine::new(Box::new(|| NOW), Box::new(|_| GitSnapshot::default()))
        .with_listening(Box::new(|port| port == 5173))
}

fn codex_line(second: u32, payload: Value) -> String {
    json!({
        "timestamp": format!("2026-11-01T10:00:{second:02}.000Z"),
        "type": "response_item",
        "payload": payload,
    })
    .to_string()
}

fn codex_message(second: u32, role: &str, kind: &str, text: &str) -> String {
    codex_line(
        second,
        json!({"type": "message", "role": role, "content": [{"type": kind, "text": text}]}),
    )
}

fn codex_conversation(dir: &TempDir) -> Conversation {
    let long = "p".repeat(200);
    let patch = "*** Begin Patch\n*** Update File: /p/lib/login.dart\n@@\n-a\n+b\n*** Add File: /p/lib/login_test.dart\n+x\n*** End Patch";
    let lines = [
        codex_message(1, "user", "input_text", "fix the login bug"),
        codex_line(
            2,
            json!({"type": "function_call", "name": "exec_command", "call_id": "c1",
                "arguments": "{\"cmd\":\"xcrun simctl boot 'iPhone 16 Pro'\\necho ready and this line runs past the sixty chars\"}"}),
        ),
        codex_line(
            3,
            json!({"type": "function_call_output", "call_id": "c1",
                "output": "Serving at http://localhost:5173/app."}),
        ),
        codex_line(
            4,
            json!({"type": "function_call", "name": "view_image", "call_id": "c2",
                "arguments": "{\"path\":\"/p/shots/screen.png\"}"}),
        ),
        codex_line(
            5,
            json!({"type": "function_call", "name": "web_search", "call_id": "c3",
                "arguments": "{\"query\":\"flutter login\"}"}),
        ),
        codex_message(6, "user", "input_text", &long),
        codex_line(
            7,
            json!({"type": "custom_tool_call", "name": "apply_patch", "call_id": "c4", "input": patch}),
        ),
        codex_message(
            8,
            "assistant",
            "output_text",
            "Done.\n```mermaid\ngraph TD; A-->B\n```",
        ),
    ];
    let path = dir.write("codex/rollout.jsonl", &(lines.join("\n") + "\n"));
    codex::read(&path.to_string_lossy())
}

fn agent_conversation() -> Conversation {
    let lines = [
        r#"{"v":1,"t":"meta","ts":1796420000000,"id":"5a1b0001","cwd":"/work/demo","model":"qwen"}"#,
        r#"{"v":1,"t":"user","ts":1796420001000,"id":"u1","text":"fix the login bug"}"#,
        r#"{"v":1,"t":"assistant","ts":1796420002000,"id":"a1","blocks":[{"type":"tool_use","id":"c1","name":"Bash","input":{"command":"xcrun simctl boot 'iPhone 16 Pro'"}},{"type":"tool_use","id":"c2","name":"Read","input":{"file_path":"/p/lib/login.dart"}},{"type":"tool_use","id":"c3","name":"Grep","input":{"pattern":"TODO","path":"/p"}},{"type":"tool_use","id":"c4","name":"Agent","input":{"description":"Research the API","prompt":"Look it up"}}]}"#,
        r#"{"v":1,"t":"tool_result","ts":1796420003000,"call":"c1","content":[{"type":"text","text":"at http://localhost:5173/app"}],"error":false}"#,
        r#"{"v":1,"t":"user","ts":1796420004000,"id":"u2","text":"now add a test"}"#,
        r#"{"v":1,"t":"assistant","ts":1796420005000,"id":"a2","blocks":[{"type":"tool_use","id":"c5","name":"Edit","input":{"file_path":"/p/lib/login.dart","old_string":"a","new_string":"b"}},{"type":"tool_use","id":"c6","name":"Write","input":{"file_path":"/p/lib/login_test.dart","content":"x"}},{"type":"text","text":"```mermaid\ngraph TD; A-->B\n```"}]}"#,
    ];
    agent::parse(&lines.join("\n"))
}

fn agy_conversation() -> Conversation {
    let mut transcript = Transcript::default();
    let at = Some(PROMPT_AT + 1.0);
    let call = |id: &str, kind: &str, raw: Value| {
        json!({"sessionUpdate": "tool_call", "toolCallId": id, "kind": kind, "title": "t",
            "rawInput": raw, "status": "completed"})
    };
    transcript.user_turn("fix the login bug", PROMPT_AT);
    let mut shell = call(
        "c1",
        "execute",
        json!({"CommandLine": "xcrun simctl boot 'iPhone 16 Pro'"}),
    );
    shell["content"] = json!([{"type": "content",
        "content": {"type": "text", "text": "at http://localhost:5173/app"}}]);
    transcript.apply(&shell, at);
    transcript.apply(
        &call("c2", "read", json!({"AbsolutePath": "/p/lib/login.dart"})),
        at,
    );
    transcript.apply(
        &call("c3", "search", json!({"Query": "TODO", "SearchPath": "/p"})),
        at,
    );
    transcript.user_turn("now add a test", PROMPT_AT + 10.0);
    transcript.apply(
        &call("c4", "edit", json!({"TargetFile": "/p/lib/login.dart"})),
        Some(PROMPT_AT + 11.0),
    );
    for chunk in ["```mermaid\ngraph TD;", " A-->B\n```"] {
        transcript.apply(
            &json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": chunk}}),
            Some(PROMPT_AT + 12.0),
        );
    }
    transcript.conversation()
}

type Shown<'a> = (&'a str, &'a str, bool, bool);

fn shown(facts: &TranscriptFacts) -> Vec<(&str, Vec<Shown<'_>>)> {
    facts
        .turns
        .iter()
        .map(|turn| {
            let calls = turn
                .calls
                .iter()
                .map(|c| (c.tool.as_str(), c.target.as_str(), c.edit, c.subagent))
                .collect();
            (turn.prompt.as_str(), calls)
        })
        .collect()
}

fn files(facts: &TranscriptFacts) -> Vec<(&str, i64)> {
    facts
        .file_edits
        .iter()
        .map(|(path, count)| (path.as_str(), *count))
        .collect()
}

#[test]
fn a_codex_conversation_gives_turns_targets_files_diagrams_and_urls() {
    let dir = TempDir::new("viz-codex");
    let facts = analyze_conversation(&codex_conversation(&dir), "main");
    let long = "p".repeat(140);
    assert_eq!(
        shown(&facts),
        [
            (
                "fix the login bug",
                vec![
                    ("Bash", "xcrun simctl boot 'iPhone 16 Pro'", false, false),
                    ("Read", "screen.png", false, false),
                    ("WebSearch", "flutter login", false, false),
                ]
            ),
            (
                long.as_str(),
                vec![("Edit", "login.dart, login_test.dart", true, false)]
            ),
        ]
    );
    assert_eq!(facts.turns[1].index, 2);
    assert_eq!(facts.turns[0].calls[0].time, Some(1_793_527_202_000.0));
    assert!(facts.turns[0].calls[1..]
        .iter()
        .all(|call| call.time.is_none()));
    assert_eq!(
        files(&facts),
        [("/p/lib/login.dart", 1), ("/p/lib/login_test.dart", 1)]
    );
    assert_eq!(facts.mermaid.len(), 1);
    assert_eq!(facts.mermaid[0].source, "graph TD; A-->B");
    assert_eq!(facts.mermaid[0].origin, "main");
    assert_eq!(facts.local_urls, ["http://localhost:5173/app"]);
    assert_eq!(facts.device_hints, ["iPhone 16 Pro"]);
    assert_eq!(facts.tool_counts.get("Edit"), Some(&1));
    assert_eq!(facts.tool_counts.len(), 4);
    assert_eq!(facts.newest_activity, Some(1_793_527_208.0));
    assert!(facts.usage.is_empty());
}

#[test]
fn a_notchling_agent_conversation_gives_the_same_shape() {
    let facts = analyze_conversation(&agent_conversation(), "main");
    assert_eq!(
        shown(&facts),
        [
            (
                "fix the login bug",
                vec![
                    (
                        "Bash",
                        "Ran xcrun simctl boot 'iPhone 16 Pro'",
                        false,
                        false
                    ),
                    ("Read", "login.dart", false, false),
                    ("Grep", "TODO in /p", false, false),
                    ("Agent", "Research the API", false, true),
                ]
            ),
            (
                "now add a test",
                vec![
                    ("Edit", "login.dart", true, false),
                    ("Write", "login_test.dart", true, false),
                ]
            ),
        ]
    );
    assert_eq!(
        files(&facts),
        [("/p/lib/login.dart", 1), ("/p/lib/login_test.dart", 1)]
    );
    assert_eq!(facts.mermaid.len(), 1);
    assert_eq!(facts.mermaid[0].source, "graph TD; A-->B");
    assert_eq!(facts.local_urls, ["http://localhost:5173/app"]);
    assert_eq!(facts.device_hints, ["iPhone 16 Pro"]);
}

#[test]
fn an_antigravity_conversation_gives_the_same_shape() {
    let facts = analyze_conversation(&agy_conversation(), "main");
    assert_eq!(
        shown(&facts),
        [
            (
                "fix the login bug",
                vec![
                    ("execute", "t", false, false),
                    ("read", "login.dart", false, false),
                    ("search", "TODO", false, false),
                ]
            ),
            ("now add a test", vec![("edit", "login.dart", true, false)]),
        ]
    );
    assert_eq!(files(&facts), [("/p/lib/login.dart", 1)]);
    assert_eq!(facts.mermaid.len(), 1);
    assert_eq!(facts.mermaid[0].source, "graph TD; A-->B");
    assert_eq!(facts.local_urls, ["http://localhost:5173/app"]);
    assert_eq!(facts.device_hints, ["iPhone 16 Pro"]);
}

#[test]
fn calls_before_the_first_prompt_go_into_a_turn_without_one() {
    let mut transcript = Transcript::default();
    transcript.apply(
        &json!({"sessionUpdate": "tool_call", "toolCallId": "c0", "kind": "read",
            "rawInput": {"path": "/p/a.rs"}}),
        None,
    );
    transcript.user_turn("go", PROMPT_AT);
    let facts = analyze_conversation(&transcript.conversation(), "main");
    assert_eq!(
        shown(&facts),
        [
            ("", vec![("read", "a.rs", false, false)]),
            ("go", Vec::new())
        ]
    );
    assert_eq!(facts.turns[0].calls[0].time, None);
}

fn session() -> Session {
    Session::new(
        "codex:T1",
        "Row",
        "/nowhere",
        Control::Job("codex:T1".into()),
        SessionState::Done,
    )
}

#[test]
fn build_from_a_conversation_draws_the_three_specs_without_a_token_chart() {
    let dir = TempDir::new("viz-codex-build");
    let mut conversation = codex_conversation(&dir);
    conversation.facts = SessionFacts {
        input_tokens: 900,
        output_tokens: 100,
        ..conversation.facts
    };
    let bundle = engine().build_from(&session(), &conversation);
    let flow = bundle.flow.flow.expect("flow");
    assert_eq!(flow.turns.len(), 2);
    assert_eq!(flow.total_calls, 4);
    assert_eq!(flow.files.len(), 2);
    assert_eq!(bundle.diagram.diagram.expect("diagram").blocks.len(), 1);
    let chart = bundle.chart.chart.expect("chart");
    assert!(chart.tokens.is_empty(), "no chart over time from one total");
    assert_eq!(chart.totals.input, 0);
    assert_eq!(chart.tools.len(), 4);
    assert_eq!(bundle.web_url.as_deref(), Some("http://localhost:5173/app"));
    assert_eq!(bundle.device_hints, ["iPhone 16 Pro"]);
    assert!(bundle.signals.has_localhost_url);
}

fn detail(spec: wire::VizSpec) -> String {
    spec.empty.and_then(|e| e.detail).expect("an empty state")
}

#[test]
fn the_empty_states_are_true_for_every_tool() {
    let bundle = engine().build_from(&session(), &Conversation::default());
    assert_eq!(
        detail(bundle.flow),
        "The timeline shows when the agent reads, edits files or runs commands."
    );
    assert_eq!(
        detail(bundle.diagram),
        "When the agent replies with a ```mermaid block, the diagram shows here."
    );
    assert_eq!(
        detail(bundle.chart),
        "The charts show once there are tokens or tool calls to count."
    );
}
