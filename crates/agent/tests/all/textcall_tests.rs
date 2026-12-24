#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::catalog::ToolsMode;
use notchling_agent::provider::textform::{repair_json, schema_error};
use notchling_agent::provider::{ChatRequest, Delta, Message, Provider, Role};
use notchling_agent::run::{Config, Session, Stop};
use notchling_agent::secrets::Masker;
use notchling_agent::tools::echo::Echo;
use notchling_agent::tools::Registry;
use notchling_agent::transcript::{self, Block, Line, Meta, Writer};
use serde_json::{json, Value};

fn request_with_tools() -> ChatRequest {
    let spec = Registry::new().with(Box::new(Echo)).specs();
    ChatRequest {
        model: "qwen".into(),
        messages: vec![Message::new(Role::User, "hi")],
        tools: spec,
        ..Default::default()
    }
}

fn chunks(parts: &[&str]) -> Vec<Value> {
    let mut all: Vec<Value> = parts.iter().map(|p| text_chunk(p)).collect();
    all.push(finish_chunk("stop"));
    all.push(usage_chunk(5, 2));
    all
}

fn complete(parts: &[&str]) -> (notchling_agent::provider::Completion, Vec<Delta>) {
    let f = fake();
    f.push(Ok(answer(&chunks(parts))));
    let mut deltas = Vec::new();
    let c = keyless(&f)
        .complete(&request_with_tools(), &cancel(), &mut |d| deltas.push(d))
        .unwrap();
    (c, deltas)
}

#[test]
fn a_hermes_call_in_the_text_becomes_a_tool_call_and_leaves_the_shown_text() {
    let (c, deltas) = complete(&[
        "Let me check.<tool_",
        "call>{\"name\": \"Echo\", \"argu",
        "ments\": {\"text\": \"hi\"}}</tool_call>",
    ]);
    assert_eq!(c.text, "Let me check.");
    assert!(c.text_calls);
    assert_eq!(c.tool_calls.len(), 1);
    assert_eq!(c.tool_calls[0].name, "Echo");
    assert_eq!(c.tool_calls[0].arguments().unwrap(), json!({"text": "hi"}));
    let shown: String = deltas
        .iter()
        .filter_map(|d| match d {
            Delta::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(shown, "Let me check.");
}

#[test]
fn a_qwen_coder_call_in_xml_form_is_parsed() {
    let (c, _) = complete(&[
        "<tool_call>\n<function=Echo>\n<parameter=text>\nhello\nthere\n</parameter>\n</function>\n</tool_call>",
    ]);
    assert_eq!(c.text, "");
    assert_eq!(c.tool_calls.len(), 1);
    assert_eq!(
        c.tool_calls[0].arguments().unwrap(),
        json!({"text": "hello\nthere"})
    );
}

#[test]
fn two_calls_and_text_between_them() {
    let (c, _) = complete(&[
        "One. <tool_call>{\"name\":\"Echo\",\"arguments\":{\"text\":\"a\"}}</tool_call> Two. ",
        "<tool_call>{\"name\":\"Echo\",\"arguments\":{\"text\":\"b\"}}</tool_call>",
    ]);
    assert_eq!(c.tool_calls.len(), 2);
    assert_ne!(c.tool_calls[0].id, c.tool_calls[1].id);
    assert_eq!(c.text, "One. Two. ");
}

#[test]
fn think_text_is_kept_apart_even_when_the_tags_are_split() {
    let (c, deltas) = complete(&[
        "<thi",
        "nk>plan the ",
        "work</th",
        "ink>\n\nThe ",
        "answer.",
    ]);
    assert_eq!(c.reasoning, "plan the work");
    assert_eq!(c.text, "The answer.");
    assert!(deltas
        .iter()
        .any(|d| matches!(d, Delta::Reasoning(t) if t.contains("plan"))));
    assert!(!deltas
        .iter()
        .any(|d| matches!(d, Delta::Text(t) if t.contains("think") || t.contains("plan"))));
}

#[test]
fn a_deepseek_call_written_as_text_becomes_tool_calls_with_or_without_spaces() {
    for gap in [" ", ""] {
        for wrapper in ["calls", "tool_calls", "function_calls"] {
            let bar = format!("<｜DSML｜{gap}");
            let shut = format!("</｜DSML｜{gap}");
            let text = format!(
                "Let me look.\n\n{bar}{wrapper}>\n{bar}invoke name=\"Echo\">\n{bar}parameter name=\"text\" string=\"true\">first\nline</｜DSML｜{gap}parameter>\n{shut}invoke>\n{bar}invoke name=\"Echo\">\n{bar}parameter name=\"text\" string=\"true\">42</｜DSML｜{gap}parameter>\n{bar}parameter name=\"times\" string=\"false\">3</｜DSML｜{gap}parameter>\n{shut}invoke>\n{shut}{wrapper}>"
            );
            let letters: Vec<char> = text.chars().collect();
            let parts: Vec<String> = letters.chunks(3).map(|c| c.iter().collect()).collect();
            let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
            let (c, deltas) = complete(&parts);
            assert_eq!(c.text.trim(), "Let me look.", "{gap:?} {wrapper}");
            assert!(c.text_calls);
            assert_eq!(c.tool_calls.len(), 2, "{gap:?} {wrapper}");
            assert_eq!(c.tool_calls[0].name, "Echo");
            assert_eq!(
                c.tool_calls[0].arguments().unwrap(),
                json!({"text": "first\nline"})
            );
            assert_eq!(
                c.tool_calls[1].arguments().unwrap(),
                json!({"text": "42", "times": 3})
            );
            assert!(!deltas
                .iter()
                .any(|d| matches!(d, Delta::Text(t) if t.contains("DSML"))));
        }
    }
}

#[test]
fn a_deepseek_call_without_a_wrapper_or_an_end_is_still_parsed() {
    let (c, _) = complete(&[
        "<｜DSML｜ invoke name=\"Echo\">\n<｜DSML｜ parameter name=\"text\" string=\"true\">hi",
    ]);
    assert_eq!(c.text, "");
    assert_eq!(c.tool_calls.len(), 1);
    assert_eq!(c.tool_calls[0].arguments().unwrap(), json!({"text": "hi"}));
    let (c, _) = complete(&["The mark <｜DSML｜ is how that model writes."]);
    assert!(c.tool_calls.is_empty());
    assert_eq!(c.text, "The mark <｜DSML｜ is how that model writes.");
}

#[test]
fn a_less_than_sign_that_is_not_a_tag_still_shows() {
    let (c, _) = complete(&["if a <", " b then <b>done</b>"]);
    assert_eq!(c.text, "if a < b then <b>done</b>");
}

#[test]
fn without_tools_in_the_request_nothing_is_parsed_out_of_the_text() {
    let f = fake();
    f.push(Ok(answer(&chunks(&[
        "<tool_call>{\"name\":\"Echo\",\"arguments\":{}}</tool_call>",
    ]))));
    let request = ChatRequest {
        model: "qwen".into(),
        messages: vec![Message::new(Role::User, "hi")],
        ..Default::default()
    };
    let c = keyless(&f)
        .complete(&request, &cancel(), &mut |_| {})
        .unwrap();
    assert!(c.tool_calls.is_empty());
    assert!(c.text.contains("<tool_call>"));
}

#[test]
fn json_is_repaired_without_a_model_call() {
    for (bad, want) in [
        (r#"{"text": "hi",}"#, json!({"text": "hi"})),
        (r#"{'text': 'hi'}"#, json!({"text": "hi"})),
        (r#"{"text": "hi""#, json!({"text": "hi"})),
        (r#"{"a": [1, 2,"#, json!({"a": [1, 2]})),
        ("```json\n{\"text\": \"hi\"}\n```", json!({"text": "hi"})),
        ("{\"text\": \"a\nb\"}", json!({"text": "a\nb"})),
    ] {
        assert_eq!(repair_json(bad), Some(want), "{bad}");
    }
    assert_eq!(repair_json("not json at all"), None);
}

#[test]
fn a_malformed_text_call_is_repaired_to_a_working_call() {
    let (c, _) =
        complete(&["<tool_call>{'name': 'Echo', 'arguments': {'text': 'hi',}}</tool_call>"]);
    assert_eq!(c.tool_calls.len(), 1);
    assert_eq!(c.tool_calls[0].arguments().unwrap(), json!({"text": "hi"}));
    let (c, _) = complete(&[
        "<tool_call>{\"name\": \"Echo\", \"arguments\": {\"text\": \"hi\"}</tool_call>",
    ]);
    assert_eq!(c.tool_calls[0].arguments().unwrap(), json!({"text": "hi"}));
}

#[test]
fn schema_errors_say_which_argument() {
    let schema = Registry::new().with(Box::new(Echo)).specs()[0]
        .parameters
        .clone();
    assert_eq!(schema_error(&json!({"text": "x"}), &schema), None);
    assert!(schema_error(&json!({}), &schema)
        .unwrap()
        .contains("text is missing"));
    assert!(schema_error(&json!({"text": 5}), &schema)
        .unwrap()
        .contains("wrong type"));
}

fn session_over<'a>(
    f: &'a std::sync::Arc<notchling_engine::providers::http_stream::ScriptedStream>,
    registry: &'a Registry,
    writer: Option<Writer>,
) -> Session<'a> {
    let p: &'static notchling_agent::provider::openai::OpenAi = Box::leak(Box::new(keyless(f)));
    Session::new(
        p,
        registry,
        Config {
            model: "qwen".into(),
            system: "system".into(),
            max_steps: 20,
            max_budget_tokens: None,
            tools: ToolsMode::Native,
            window: 32768,
            source: "oneshot".into(),
            context: String::new(),
        },
        std::env::temp_dir(),
        writer,
        Masker::none(),
    )
}

#[test]
fn bad_arguments_get_two_retries_with_the_schema_then_the_turn_ends() {
    let f = fake();
    for n in 1..=3 {
        f.push(Ok(tool_answer(
            &format!("c{n}"),
            "Echo",
            &format!("{{\"text\": {n}}}"),
        )));
    }
    let registry = Registry::new().with(Box::new(Echo));
    let mut s = session_over(&f, &registry, None);
    let mut results = Vec::new();
    let out = s.run("go", &cancel(), &mut |e| {
        if let notchling_agent::run::Event::ToolResult { content, .. } = e {
            results.push(content.to_string());
        }
    });
    assert_eq!(out.stop, Stop::Error);
    assert!(out.error.unwrap().contains("keeps sending"));
    assert_eq!(results.len(), 3);
    assert!(results[0].contains("wrong type") && results[0].contains("\"properties\""));
    assert_eq!(f.requests().len(), 3);
}

#[test]
fn a_retry_that_fits_runs_and_resets_the_count() {
    let f = fake();
    f.push(Ok(tool_answer("c1", "Echo", "{\"text\": 1}")));
    f.push(Ok(tool_answer("c2", "Echo", "{\"text\": 2}")));
    f.push(Ok(tool_answer("c3", "Echo", "{'text': 'fine',}")));
    f.push(Ok(tool_answer("c4", "Echo", "{\"text\": 4}")));
    f.push(Ok(text_answer("done")));
    let registry = Registry::new().with(Box::new(Echo));
    let mut s = session_over(&f, &registry, None);
    let mut results = Vec::new();
    let out = s.run("go", &cancel(), &mut |e| {
        if let notchling_agent::run::Event::ToolResult { content, error, .. } = e {
            results.push((content.to_string(), error));
        }
    });
    assert_eq!(out.stop, Stop::Done, "{:?}", out.error);
    assert_eq!(results[2], ("fine".to_string(), false));
}

#[test]
fn resume_rebuilds_the_history_and_closes_calls_that_never_got_a_result() {
    let home = temp("resume-unit");
    let meta = Meta {
        id: "s1".into(),
        cwd: "/x".into(),
        endpoint: "e".into(),
        host: String::new(),
        api: "openai".into(),
        model: "qwen".into(),
        mode: "ask".into(),
        network: false,
        sandbox: "none".into(),
        tool_calls: "auto".into(),
        profile: "full".into(),
        parent: None,
        agent: "0".into(),
        instructions: Vec::new(),
    };
    let mut w = Writer::create(&home, meta, 1_700_000_000_000, Masker::none()).unwrap();
    let path = w.path().to_path_buf();
    w.append(
        1,
        Line::User {
            id: "u1".into(),
            text: "first".into(),
            attachments: Vec::new(),
            source: "terminal".into(),
            outbox: None,
        },
    )
    .unwrap();
    w.append(
        2,
        Line::Assistant {
            id: "a1".into(),
            turn: 1,
            blocks: vec![
                Block::Text {
                    text: "looking".into(),
                },
                Block::ToolUse {
                    id: "k1".into(),
                    name: "Echo".into(),
                    input: json!({"text": "x"}),
                },
            ],
            interrupted: None,
        },
    )
    .unwrap();
    w.append(
        3,
        Line::TurnStart {
            turn: 1,
            model: "qwen".into(),
        },
    )
    .unwrap();
    drop(w);
    let records = transcript::read(&path).unwrap();
    let f = fake();
    f.push(Ok(text_answer("ok")));
    let registry = Registry::new().with(Box::new(Echo));
    let appended = Writer::append_to(&path, Masker::none()).unwrap();
    let mut s = session_over(&f, &registry, Some(appended));
    s.resume(&records);
    assert_eq!(s.turns(), 1);
    s.run("second", &cancel(), &mut |_| {});
    let body = String::from_utf8(f.requests()[0].body.clone().unwrap()).unwrap();
    let v: Value = serde_json::from_str(&body).unwrap();
    let roles: Vec<&str> = v["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool", "user"]);
    assert_eq!(v["messages"][3]["tool_call_id"], "k1");
    let after = transcript::read(&path).unwrap();
    assert!(after.iter().any(|r| matches!(
        &r.line,
        Line::ToolResult { call, error: true, .. } if call == "k1"
    )));
    assert!(after
        .iter()
        .any(|r| matches!(&r.line, Line::User { id, .. } if id == "u2")));
}

fn raw_answer(
    chunks: &[Value],
    done: bool,
) -> notchling_engine::providers::http_stream::ScriptedAnswer {
    let mut body = String::new();
    for c in chunks {
        body.push_str(&format!("data: {c}\n\n"));
    }
    if done {
        body.push_str("data: [DONE]\n\n");
    }
    notchling_engine::providers::http_stream::ScriptedAnswer::split(200, &body, 7)
}

fn run_cut(finish: Option<&str>, done: bool, args: &str) -> Vec<(String, bool)> {
    let f = fake();
    let mut chunks = vec![
        call_chunk(0, Some("c1"), Some("Echo"), ""),
        call_chunk(0, None, None, args),
    ];
    if let Some(reason) = finish {
        chunks.push(finish_chunk(reason));
    }
    f.push(Ok(raw_answer(&chunks, done)));
    f.push(Ok(text_answer("done")));
    let registry = Registry::new().with(Box::new(Echo));
    let mut s = session_over(&f, &registry, None);
    let mut results = Vec::new();
    let out = s.run("go", &cancel(), &mut |e| {
        if let notchling_agent::run::Event::ToolResult { content, error, .. } = e {
            results.push((content.to_string(), error));
        }
    });
    assert_eq!(out.stop, Stop::Done, "{:?}", out.error);
    results
}

#[test]
fn a_call_cut_by_the_length_limit_is_not_run() {
    let results = run_cut(Some("length"), true, "{\"text\": \"par");
    assert_eq!(results.len(), 1);
    assert!(results[0].0.contains("cut off") && results[0].1);
    assert_ne!(results[0].0, "par");
}

#[test]
fn a_call_in_a_stream_that_just_ended_is_not_run_when_it_needed_repair() {
    let results = run_cut(None, false, "{\"text\": \"par");
    assert!(results[0].0.contains("cut off") && results[0].1);
}

#[test]
fn a_whole_call_still_runs_when_the_stream_stopped_at_the_limit() {
    let results = run_cut(Some("length"), true, "{\"text\": \"whole\"}");
    assert_eq!(results[0], ("whole".to_string(), false));
    let results = run_cut(None, false, "{\"text\": \"whole\"}");
    assert_eq!(results[0], ("whole".to_string(), false));
}

#[test]
fn a_repaired_call_still_runs_after_a_normal_finish() {
    let results = run_cut(Some("tool_calls"), true, "{'text': 'fine',}");
    assert_eq!(results[0], ("fine".to_string(), false));
}

#[test]
fn resume_replays_a_bad_call_as_json_the_server_can_read() {
    let home = temp("resume-raw");
    let meta = Meta {
        id: "s2".into(),
        cwd: "/x".into(),
        endpoint: "e".into(),
        host: String::new(),
        api: "openai".into(),
        model: "qwen".into(),
        mode: "ask".into(),
        network: false,
        sandbox: "none".into(),
        tool_calls: "auto".into(),
        profile: "full".into(),
        parent: None,
        agent: "0".into(),
        instructions: Vec::new(),
    };
    let mut w = Writer::create(&home, meta, 1_700_000_000_000, Masker::none()).unwrap();
    let path = w.path().to_path_buf();
    w.append(
        2,
        Line::Assistant {
            id: "a1".into(),
            turn: 1,
            blocks: vec![Block::ToolUse {
                id: "k1".into(),
                name: "Echo".into(),
                input: Value::String("{oops".into()),
            }],
            interrupted: None,
        },
    )
    .unwrap();
    drop(w);
    let records = transcript::read(&path).unwrap();
    let f = fake();
    f.push(Ok(text_answer("ok")));
    let registry = Registry::new().with(Box::new(Echo));
    let mut s = session_over(&f, &registry, None);
    s.resume(&records);
    s.run("next", &cancel(), &mut |_| {});
    let body = String::from_utf8(f.requests()[0].body.clone().unwrap()).unwrap();
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        v["messages"][1]["tool_calls"][0]["function"]["arguments"],
        "{}"
    );
}
