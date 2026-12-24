#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::catalog::ToolsMode;
use notchling_agent::permission::{Answer, Mode, Permissions, Prompter};
use notchling_agent::provider::textform::{repair_json, schema_error};
use notchling_agent::provider::{ChatRequest, Delta, Message, Provider, Role};
use notchling_agent::run::{Config, Session, Stop};
use notchling_agent::secrets::Masker;
use notchling_agent::tools::echo::Echo;
use notchling_agent::tools::Registry;
use notchling_agent::transcript::{self, Block, Line, Meta, Writer};
use serde_json::{json, Value};
use std::sync::Arc;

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

fn in_pieces(text: &str, size: usize) -> (notchling_agent::provider::Completion, String) {
    let letters: Vec<char> = text.chars().collect();
    let parts: Vec<String> = letters.chunks(size).map(|c| c.iter().collect()).collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let (c, deltas) = complete(&parts);
    let shown = deltas
        .iter()
        .filter_map(|d| match d {
            Delta::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    (c, shown)
}

const HERMES: &str = "<tool_call>{\"name\":\"Echo\",\"arguments\":{\"text\":\"hi\"}}</tool_call>";
const FUNCTION: &str = "<function=Echo><parameter=text>hi</parameter></function>";
const DEEPSEEK: &str = "<｜DSML｜ invoke name=\"Echo\"><｜DSML｜ parameter name=\"text\" string=\"true\">hi</｜DSML｜ parameter></｜DSML｜ invoke>";

#[test]
fn a_call_quoted_in_code_is_text() {
    for call in [HERMES, FUNCTION, DEEPSEEK] {
        for text in [
            format!("It writes:\n\n```xml\n{call}\n```\nThat is all."),
            format!("It writes:\n~~~\n{call}\n~~~"),
            format!("- In a list:\n\n      ````\n      ```\n      {call}\n      ````"),
            format!("A fence with a fence in it:\n```\n```python\n{call}\n```"),
            format!("An open fence:\n```\n{call}"),
            format!("Write `{call}` on a line."),
            format!("Write ``a ` {call}`` like this."),
        ] {
            for size in [1, 5, usize::MAX] {
                let (c, shown) = in_pieces(&text, size);
                assert!(c.tool_calls.is_empty(), "{size}: {text}");
                assert_eq!(c.text, text, "{size}");
                assert_eq!(shown, text, "{size}");
            }
        }
    }
}

#[test]
fn a_call_after_code_still_runs() {
    for call in [HERMES, FUNCTION, DEEPSEEK] {
        for before in [
            "Use `echo`.\n",
            "Use `echo` then ",
            "```sh\nls\n```\n",
            "```\na\n```  \n",
            "A stray ` mark.\n",
            "```inline``` then ",
        ] {
            for size in [1, 5, usize::MAX] {
                let (c, _) = in_pieces(&format!("{before}{call}"), size);
                assert_eq!(c.tool_calls.len(), 1, "{size}: {before}{call}");
                assert_eq!(c.tool_calls[0].name, "Echo");
            }
        }
    }
}

const SPLITS: &[(&str, Option<&str>)] = &[
    (
        "Models write {tag} tags, like this:\n```\n{call}\n```",
        None,
    ),
    ("{tag} tags look like this:\n```\n{call}\n```", None),
    ("{tag}\n```\n{call}\n```", None),
    ("Models write {tag} tags, like `{call}` here.", None),
    (
        "Models write {tag} tags.\n~~~\n{call}\n~~~\n{call}",
        Some("Models write {tag} tags.\n~~~\n{call}\n~~~\n"),
    ),
    ("DeepSeek writes:\n```xml\n{call}\n```\nThat is all.", None),
    ("Write `{call}` on a line.", None),
    (
        "Make the parser accept `{tag}` calls, so that a -> b holds.",
        None,
    ),
    (
        "Make the parser accept {tag} calls, so that a -> b holds.",
        None,
    ),
    (
        "Make the parser accept {tag} calls -> done.\n{call}",
        Some("Make the parser accept {tag} calls -> done.\n"),
    ),
    (
        "1. ```sh\n   ls\n   ```\n{call}",
        Some("1. ```sh\n   ls\n   ```\n"),
    ),
    (
        "Here it is: ```sh\nls\n```\n{call}",
        Some("Here it is: ```sh\nls\n```\n"),
    ),
    ("Here it is: ```sh\nls\n```\nAnd:\n```\n{call}\n```", None),
    ("Here it is: ```sh\n{call}\n```", None),
    ("```\nls\n``` {call}", Some("```\nls\n``` ")),
    ("```\nls\n```{call}", Some("```\nls\n```")),
    ("```\nls\n```Then {call}", Some("```\nls\n```Then ")),
    ("```\nls\n```Done.\n{call}", None),
    ("```\nls\n``` Done.\n{call}", Some("```\nls\n``` Done.\n")),
    ("- ~~~\n  {call}\n  ~~~", None),
    ("* ```\n  {call}\n  ```", None),
    ("2. ```\n   {call}", None),
    ("> ```\n> {call}\n> ```", None),
    ("> ```\n> ls\n> ```\n{call}", Some("> ```\n> ls\n> ```\n")),
    ("```\n> ```\n{call}\n```", None),
    ("````\n```\n{call}\n````", None),
    ("```\n```python\n{call}\n```", None),
    ("Say ```{call}``` once.", None),
    ("```ls``` then {call}", Some("```ls``` then ")),
    ("Here: ~~~\n{call}\n~~~", None),
    ("Write ``a ` {call}`` like this.", None),
    ("Start ` then {call} and ` end.", None),
    ("A stray ` mark. {call}", Some("A stray ` mark. ")),
    ("Two `` marks ` here: {call}", Some("Two `` marks ` here: ")),
    ("Start ` then\n{call} ` end", Some("Start ` then\n` end")),
];

#[test]
fn a_call_runs_or_shows_by_whether_it_is_quoted_however_it_streams() {
    let mut wrong = Vec::new();
    for (call, tag) in [
        (HERMES, "<tool_call>"),
        (FUNCTION, "<function=NAME>"),
        (DEEPSEEK, "<｜DSML｜ calls>"),
    ] {
        for (row, runs) in SPLITS {
            let filled = |text: &str| text.replace("{call}", call).replace("{tag}", tag);
            let text = filled(row);
            let want = runs.map_or_else(|| text.clone(), filled);
            for size in [1, 5, usize::MAX] {
                let (c, shown) = in_pieces(&text, size);
                let calls = c.tool_calls.len();
                if calls != usize::from(runs.is_some()) || shown != want || c.text != want {
                    wrong.push(format!(
                        "{size}: {text:?} ran {calls}, showed {shown:?}, kept {:?}",
                        c.text
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_call_over_several_lines_in_inline_code_or_a_nested_fence_is_text() {
    let hermes =
        "<tool_call>\n{\"name\": \"Echo\", \"arguments\": {\"text\": \"hi\"}}\n</tool_call>";
    let function = "<function=Echo>\n<parameter=text>\nhi\n</parameter>\n</function>";
    let nested = format!("<tool_call>\n{function}\n</tool_call>");
    let mut wrong = Vec::new();
    for call in [hermes, function, &nested, HERMES, DEEPSEEK] {
        let rows = [
            (format!("Write `{call}` for a call."), 0),
            (format!("Write `{call}` for a call.\n{call}"), 1),
            (format!("The `<tool_call> tag.\n\n{call}"), 1),
            (
                format!("The closing ``` is missing in README.md, adding it.\n{call}"),
                1,
            ),
            (
                format!("The closing ~~~ is missing in README.md, adding it.\n{call}"),
                1,
            ),
            (
                format!("```markdown\n```xml title=\"call\"\n{call}\n```\n```"),
                0,
            ),
            (
                format!("```markdown\n```rust src/main.rs\n{call}\n```\n```"),
                0,
            ),
        ];
        for (text, runs) in rows {
            for size in [1, 5, usize::MAX] {
                let (c, _) = in_pieces(&text, size);
                if c.tool_calls.len() != runs || (runs == 0 && c.text != text) {
                    wrong.push(format!("{size}: {text:?} ran {}", c.tool_calls.len()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn an_opener_without_its_end_in_the_middle_of_a_line_is_prose() {
    for opener in [
        "<tool_call>",
        "<function=NAME>",
        "<｜DSML｜ invoke name=\"Echo\">",
        "<｜DSML｜ calls>",
    ] {
        let mention = format!("Make the parser accept {opener} calls -> done.\nThen stop.");
        for size in [1, 5, usize::MAX] {
            let (c, shown) = in_pieces(&mention, size);
            assert!(c.tool_calls.is_empty(), "{size}: {mention}");
            assert_eq!(c.text, mention, "{size}");
            assert_eq!(shown, mention, "{size}");
            for call in [HERMES, DEEPSEEK] {
                let text = format!("{mention}\n{call}");
                let (c, _) = in_pieces(&text, size);
                assert_eq!(c.tool_calls.len(), 1, "{size}: {text}");
                assert_eq!(c.tool_calls[0].name, "Echo");
                assert_eq!(c.text.trim_end(), mention, "{size}");
            }
        }
    }
    let on_its_own_line = "Let me check.\n<function=Echo>\n<parameter=text>\nhi";
    let (c, _) = in_pieces(on_its_own_line, 5);
    assert_eq!(c.tool_calls.len(), 1);
    assert_eq!(c.text, "Let me check.\n");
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

struct Allows;

impl Prompter for Allows {
    fn confirm(&self, _: &str, _: &str) -> Answer {
        Answer::Yes
    }

    fn ask(&self, _: &str, _: &[String]) -> Option<String> {
        None
    }
}

struct Told {
    results: Vec<(String, bool)>,
    files: Vec<(String, String)>,
}

fn told_in_text(text: &str, finish: Option<&str>) -> Told {
    let f = fake();
    let mut chunks = vec![text_chunk(text)];
    if let Some(reason) = finish {
        chunks.push(finish_chunk(reason));
    }
    f.push(Ok(raw_answer(&chunks, finish.is_some())));
    f.push(Ok(text_answer("done")));
    let registry = Registry::standard();
    let folder = temp("cut-text-call");
    let cwd = folder.canonicalize().unwrap();
    let p = keyless(&f);
    let config = Config {
        model: "qwen".into(),
        system: "system".into(),
        max_steps: 5,
        max_budget_tokens: None,
        tools: ToolsMode::Native,
        window: 32768,
        source: "oneshot".into(),
        context: String::new(),
    };
    let mut s = Session::new(&p, &registry, config, cwd.clone(), None, Masker::none())
        .with_permissions(Permissions::new(Mode::Ask, Some(Arc::new(Allows))));
    let mut results = Vec::new();
    let out = s.run("go", &cancel(), &mut |e| {
        if let notchling_agent::run::Event::ToolResult { content, error, .. } = e {
            results.push((content.to_string(), error));
        }
    });
    assert_eq!(out.stop, Stop::Done, "{:?}", out.error);
    let files = std::fs::read_dir(&cwd)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    Told { results, files }
}

fn dsml(tool: &str, parameters: &[(&str, &str, bool)]) -> String {
    let mut text = format!("<｜DSML｜ calls>\n<｜DSML｜ invoke name=\"{tool}\">");
    for (name, value, ended) in parameters {
        text.push_str(&format!(
            "\n<｜DSML｜ parameter name=\"{name}\" string=\"true\">{value}"
        ));
        if *ended {
            text.push_str("</｜DSML｜ parameter>");
        }
    }
    text
}

fn cut_writes() -> Vec<(&'static str, String)> {
    let path = ("file_path", "made.txt", true);
    let function = "<function=Write>\n<parameter=file_path>\nmade.txt\n</parameter>\n<parameter=content>\nfirst half";
    let hermes = "<tool_call>\n{\"name\": \"Write\", \"arguments\": {\"file_path\": \"made.txt\", \"content\": \"first half";
    vec![
        (
            "dsml, inside a value",
            dsml("Write", &[path, ("content", "first half", false)]),
        ),
        (
            "dsml, after a value",
            dsml("Write", &[path, ("content", "first half", true)]),
        ),
        ("function, inside a value", function.to_string()),
        (
            "function, after a value",
            format!("{function}\n</parameter>\n"),
        ),
        (
            "function, a value that names the end",
            format!("{function} </function>"),
        ),
        ("tool_call, inside a value", hermes.to_string()),
        ("tool_call, after the json", format!("{hermes}\"}}}}\n")),
        (
            "tool_call, a value that names the end",
            format!("{hermes} </tool_call>"),
        ),
        (
            "tool_call around a whole function",
            format!("<tool_call>\n{function}\n</parameter>\n</function>\n"),
        ),
    ]
}

fn cut_commands() -> Vec<(&'static str, String)> {
    let command = "printf x > made.txt";
    vec![
        ("dsml", dsml("Bash", &[("command", command, false)])),
        (
            "function",
            format!("<function=Bash>\n<parameter=command>\n{command}"),
        ),
        (
            "tool_call",
            format!("<tool_call>\n{{\"name\": \"Bash\", \"arguments\": {{\"command\": \"{command}"),
        ),
        (
            "tool_call, after the json",
            format!("<tool_call>\n{{\"name\": \"Bash\", \"arguments\": {{\"command\": \"{command}\"}}}}\n"),
        ),
    ]
}

#[test]
fn a_call_written_as_text_without_its_end_never_runs_when_the_answer_was_cut() {
    for (name, text) in cut_writes().into_iter().chain(cut_commands()) {
        for finish in [Some("length"), None] {
            let told = told_in_text(&text, finish);
            assert_eq!(told.files, [], "{name} {finish:?}: {:?}", told.results);
            assert_eq!(told.results.len(), 1, "{name} {finish:?}");
            assert!(
                told.results[0].0.contains("cut off") && told.results[0].1,
                "{name} {finish:?}: {:?}",
                told.results
            );
        }
    }
}

#[test]
fn a_call_written_as_text_without_its_end_still_runs_after_a_normal_finish() {
    for (name, text) in cut_writes() {
        if name.contains("names the end") {
            continue;
        }
        let told = told_in_text(&text, Some("stop"));
        assert_eq!(
            told.files,
            [("made.txt".to_string(), "first half".to_string())],
            "{name}: {:?}",
            told.results
        );
    }
}

#[test]
fn a_closed_call_with_loose_json_still_runs_when_the_answer_was_cut() {
    let arguments =
        "{\"name\": \"Write\", \"arguments\": {\"file_path\": \"made.txt\", \"content\": ";
    for json in [
        format!("{arguments}\"first\nhalf\"}}}}"),
        format!("{arguments}\"first\\nhalf\",}}}}"),
    ] {
        let text = format!("<tool_call>\n{json}\n</tool_call>");
        for finish in [Some("length"), None] {
            let told = told_in_text(&text, finish);
            assert_eq!(
                told.files,
                [("made.txt".to_string(), "first\nhalf".to_string())],
                "{json:?} {finish:?}: {:?}",
                told.results
            );
        }
    }
}

#[test]
fn nothing_inside_a_cut_call_that_began_in_a_line_is_run() {
    let inner = "<｜DSML｜ invoke name=\"Bash\"><｜DSML｜ parameter name=\"command\" string=\"true\">printf x > made.txt</｜DSML｜ parameter></｜DSML｜ invoke>";
    for text in [
        format!("Writing it.<function=Write>\n<parameter=file_path>\nnotes.md\n</parameter>\n<parameter=content>\n{inner}\nand"),
        format!("Writing it. <tool_call>{{\"name\": \"Write\", \"arguments\": {{\"file_path\": \"notes.md\", \"content\": \"\n{inner}\nand"),
    ] {
        let told = told_in_text(&text, Some("length"));
        assert_eq!(told.files, [], "{text}: {:?}", told.results);
        assert_eq!(told.results.len(), 1, "{text}: {:?}", told.results);
        assert!(told.results[0].0.contains("cut off"), "{:?}", told.results);
    }
}

#[test]
fn a_whole_call_written_as_text_still_runs_when_a_later_one_was_cut() {
    let write = |path: &str, content: &str| {
        format!("<function=Write>\n<parameter=file_path>\n{path}\n</parameter>\n<parameter=content>\n{content}\n</parameter>")
    };
    let text = format!(
        "{}\n</function>\n{}",
        write("made.txt", "all of it"),
        write("other.txt", "half")
    );
    let told = told_in_text(&text, Some("length"));
    assert_eq!(
        told.files,
        [("made.txt".to_string(), "all of it".to_string())]
    );
    assert_eq!(told.results.len(), 2, "{:?}", told.results);
    assert!(told.results[1].0.contains("cut off"), "{:?}", told.results);
}
