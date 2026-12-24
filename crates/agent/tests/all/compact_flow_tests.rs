#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::catalog::ToolsMode;
use notchling_agent::cli::{self, Deps};
use notchling_agent::permission::{Mode, Permissions, TerminalPrompter};
use notchling_agent::run::{Config, Event, Session, Stop};
use notchling_agent::secrets::{MapEnv, Masker};
use notchling_agent::tools::{echo::Echo, Registry};
use notchling_agent::transcript::{self, Line, Meta, Writer};
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::{json, Value};
use std::io::{self, Cursor, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn config(window: u64) -> Config {
    Config {
        model: "q".into(),
        system: "System.".into(),
        max_steps: 10,
        max_budget_tokens: None,
        tools: ToolsMode::Auto,
        window,
        source: "terminal".into(),
        context: String::new(),
    }
}

fn writer(folder: &Path) -> Writer {
    Writer::create(
        folder,
        Meta {
            id: "session".into(),
            cwd: folder.display().to_string(),
            endpoint: "local".into(),
            host: String::new(),
            api: "openai".into(),
            model: "q".into(),
            mode: "ask".into(),
            network: false,
            sandbox: "none".into(),
            tool_calls: "auto".into(),
            profile: "full".into(),
            parent: None,
            agent: "test".into(),
            instructions: vec![],
        },
        1,
        Masker::none(),
    )
    .unwrap()
}

fn body(f: &ScriptedStream, index: usize) -> Value {
    serde_json::from_slice(f.requests()[index].body.as_ref().unwrap()).unwrap()
}

fn models(context: u64) -> ScriptedAnswer {
    ScriptedAnswer::new(
        200,
        &json!({"data": [{"id": "q", "max_model_len": context}]}).to_string(),
    )
}

fn with_the_long_request(summary: &str) -> String {
    let long = "history ".repeat(750);
    let (head, tail) = (&long[..682], &long[5659..]);
    format!("{summary}\n\nThe user's own messages from before this summary, word for word, oldest first:\n<user_message>\n{head}\n[… 4977 bytes left out …]\n{tail}\n</user_message>")
}

#[test]
fn automatic_compaction_keeps_the_tail_and_records_its_boundary() {
    let f = fake();
    f.push(Ok(answer(&[
        text_chunk("Old answer."),
        finish_chunk("stop"),
        usage_chunk(2000, 3),
    ])));
    f.push(Ok(text_answer("Summary from the model.")));
    f.push(Ok(text_answer("Next answer.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let writer = writer(dir.path());
    let path = writer.path().to_path_buf();
    let registry = Registry::new().with(Box::new(Echo));
    let mut session = Session::new(
        &p,
        &registry,
        config(4096),
        dir.path().into(),
        Some(writer),
        Masker::none(),
    );
    session.run(&"history ".repeat(750), &cancel(), &mut |_| {});
    let recent = "recent ".repeat(120);
    let result = session.run(&recent, &cancel(), &mut |_| {});
    assert_eq!(result.stop, Stop::Done);
    assert_eq!(result.text, "Next answer.");
    assert_eq!(result.usage.input, 20);
    let summary_request = body(&f, 1);
    assert!(summary_request.get("tools").is_none());
    assert!(summary_request["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("Preserve the user's goals"));
    let source = summary_request["messages"][1]["content"].as_str().unwrap();
    assert!(source.contains("history history"));
    assert!(!source.contains("recent recent"));
    let next = body(&f, 2);
    assert!(next.get("tools").is_some());
    assert_eq!(
        next["messages"][1]["content"],
        with_the_long_request("Summary of the earlier conversation:\nSummary from the model.")
    );
    assert_eq!(
        next["messages"].as_array().unwrap().last().unwrap()["content"],
        recent
    );
    let lines = transcript::read(&path).unwrap();
    assert!(matches!(
        lines.iter().find(|record| matches!(&record.line, Line::Compaction { .. })).map(|r| &r.line),
        Some(Line::Compaction { up_to: Some(id), before: Some(before), after: Some(after), .. }) if id == "u1" && after < before
    ));
}

fn told(context: &str) -> Config {
    Config {
        context: context.into(),
        ..config(4096)
    }
}

fn user_texts(body: &Value) -> Vec<String> {
    let messages = body["messages"].as_array().unwrap().iter();
    messages
        .filter(|m| m["role"] == "user")
        .map(|m| m["content"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_compacted_session_still_knows_where_it_runs() {
    let f = fake();
    f.push(Ok(answer(&[
        text_chunk("Old answer."),
        finish_chunk("stop"),
        usage_chunk(2000, 3),
    ])));
    f.push(Ok(text_answer("Summary from the model.")));
    f.push(Ok(text_answer("Next answer.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let writer = writer(dir.path());
    let path = writer.path().to_path_buf();
    let registry = Registry::new().with(Box::new(Echo));
    let mut session = Session::new(
        &p,
        &registry,
        told("Folder: /x\nMCP servers: a."),
        dir.path().into(),
        Some(writer),
        Masker::none(),
    );
    session.run(&"history ".repeat(750), &cancel(), &mut |_| {});
    let recent = "recent ".repeat(120);
    session.run(&recent, &cancel(), &mut |_| {});
    let next = user_texts(&body(&f, 2));
    assert_eq!(
        next[0],
        with_the_long_request("Summary of the earlier conversation:\nSummary from the model.\n\nFolder: /x\nMCP servers: a.")
    );
    assert_eq!(next[1..], [recent]);
    let kept = std::fs::read_to_string(&path).unwrap();
    assert!(
        !kept.contains("MCP servers: a."),
        "only the model reads them"
    );
}

#[test]
fn a_reopened_session_that_compacts_at_once_is_told_once() {
    let lines: String = [
        json!({"v": 1, "t": "user", "ts": 1, "id": "u1", "text": "history ".repeat(750), "source": "terminal"}),
        json!({"v": 1, "t": "assistant", "ts": 2, "id": "a1-1", "turn": 1, "blocks": [{"type": "text", "text": "Okay"}]}),
        json!({"v": 1, "t": "usage", "ts": 3, "turn": 1, "model": "q", "input": 2000, "cached": 0, "output": 3, "reasoning": 0, "window": 4096}),
    ]
    .iter()
    .map(|line| format!("{line}\n"))
    .collect();
    let f = fake();
    f.push(Ok(text_answer("Summary from the model.")));
    f.push(Ok(text_answer("Next answer.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let mut session = Session::new(
        &p,
        &registry,
        told("Folder: /x\nMCP servers: a."),
        dir.path().into(),
        None,
        Masker::none(),
    );
    session.resume(&transcript::parse_lines(&lines));
    let recent = "recent ".repeat(120);
    session.run(&recent, &cancel(), &mut |_| {});
    assert_eq!(
        user_texts(&body(&f, 1)),
        [
            with_the_long_request("Summary of the earlier conversation:\nSummary from the model."),
            format!("Folder: /x\nMCP servers: a.\n\n{recent}"),
        ]
    );
}

#[test]
fn a_reopened_session_is_told_once_where_it_runs_now() {
    let lines = transcript::parse_lines(concat!(
        "{\"v\":1,\"t\":\"user\",\"ts\":1,\"id\":\"u1\",\"text\":\"First\",\"source\":\"terminal\"}\n",
        "{\"v\":1,\"t\":\"assistant\",\"ts\":2,\"id\":\"a1-1\",\"turn\":1,\"blocks\":[{\"type\":\"text\",\"text\":\"Okay\"}]}\n",
    ));
    let f = fake();
    f.push(Ok(text_answer("Second answer.")));
    f.push(Ok(text_answer("Third answer.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let mut session = Session::new(
        &p,
        &registry,
        told("Folder: /x\nMCP servers: a."),
        dir.path().into(),
        None,
        Masker::none(),
    );
    session.resume(&lines);
    session.run("Second", &cancel(), &mut |_| {});
    session.run("Third", &cancel(), &mut |_| {});
    assert_eq!(
        user_texts(&body(&f, 1)),
        ["First", "Folder: /x\nMCP servers: a.\n\nSecond", "Third"]
    );
}

#[test]
fn resumes_the_golden_from_the_last_summary_and_closes_pending_calls() {
    let f = fake();
    f.push(Ok(text_answer("Continued.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let mut session = Session::new(
        &p,
        &registry,
        config(32_768),
        dir.path().into(),
        None,
        Masker::none(),
    );
    let lines = transcript::parse_lines(include_str!("../fixtures/compact-resume.jsonl"));
    session.resume(&lines);
    assert_eq!(session.turns(), 2);
    assert_eq!(
        session.run("Next.", &cancel(), &mut |_| {}).stop,
        Stop::Done
    );
    let expected: Value =
        serde_json::from_str(include_str!("../fixtures/compact-resume.messages.json")).unwrap();
    assert_eq!(body(&f, 0)["messages"], expected);
}

#[test]
fn resume_uses_the_latest_usage_from_the_rebuilt_context() {
    let lines = transcript::parse_lines(concat!(
        "{\"v\":1,\"t\":\"user\",\"ts\":1,\"id\":\"u1\",\"text\":\"Original\",\"source\":\"terminal\"}\n",
        "{\"v\":1,\"t\":\"compaction\",\"ts\":2,\"summary\":\"Recap\",\"upTo\":\"u1\"}\n",
        "{\"v\":1,\"t\":\"user\",\"ts\":3,\"id\":\"u2\",\"text\":\"New question\",\"source\":\"terminal\"}\n",
        "{\"v\":1,\"t\":\"assistant\",\"ts\":4,\"id\":\"a2-1\",\"turn\":2,\"blocks\":[{\"type\":\"text\",\"text\":\"Okay\"}]}\n",
        "{\"v\":1,\"t\":\"usage\",\"ts\":5,\"turn\":2,\"model\":\"q\",\"input\":1200,\"cached\":0,\"output\":1,\"reasoning\":0,\"window\":32768}\n",
    ));
    let f = fake();
    f.push(Ok(answer(&[text_chunk("Done"), finish_chunk("stop")])));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let mut session = Session::new(
        &p,
        &registry,
        config(32_768),
        dir.path().into(),
        None,
        Masker::none(),
    );
    session.resume(&lines);
    let result = session.run("Next", &cancel(), &mut |_| {});
    assert_eq!(result.stop, Stop::Done);
    assert_eq!(result.context.used, 1203);
}

#[test]
fn resume_leaves_out_the_usage_of_an_answer_that_was_empty() {
    let line = |t: &str, more: Value| {
        let mut line = json!({"v": 1, "ts": 1, "t": t});
        line.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        format!("{line}\n")
    };
    let user = |id: &str| json!({"id": id, "text": "Question", "source": "terminal"});
    let usage = |turn: u32, input: u64| json!({"turn": turn, "model": "q", "input": input, "cached": 0, "output": 1, "reasoning": 0, "window": 32768});
    let blocks = json!([{"type": "text", "text": "Okay"}]);
    let lines = transcript::parse_lines(
        &[
            line("user", user("u1")),
            line(
                "assistant",
                json!({"id": "a1-1", "turn": 1, "blocks": blocks}),
            ),
            line("usage", usage(1, 1200)),
            line("user", user("u2")),
            line("usage", usage(2, 9000)),
        ]
        .concat(),
    );
    let f = fake();
    f.push(Ok(answer(&[text_chunk("Done"), finish_chunk("stop")])));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let (config, cwd) = (config(32_768), dir.path().into());
    let mut session = Session::new(&p, &registry, config, cwd, None, Masker::none());
    session.resume(&lines);
    let result = session.run("Next", &cancel(), &mut |_| {});
    assert_eq!(result.stop, Stop::Done);
    let used = result.context.used;
    assert!((1200..1300).contains(&used), "{used}");
}

#[test]
fn compaction_wire_line_round_trips_with_both_boundary_spellings() {
    let schema = schema::load();
    for fields in [
        json!({"summary": "short", "upTo": "r1"}),
        json!({"summary": "short", "upto": "r1", "before": 600, "after": 12}),
        json!({"summary": "short", "upTo": "r1", "upto": "r1", "before": 600, "after": 12}),
    ] {
        let mut line = json!({"v": 1, "ts": 10, "t": "compaction"});
        line.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        schema::check(&schema, &schema, &line, "line").unwrap();
        let record: transcript::Record = serde_json::from_value(line.clone()).unwrap();
        assert_eq!(serde_json::to_value(record).unwrap(), line);
    }
}

fn read_args(path: &str, limit: u32) -> String {
    json!({"file_path": path, "offset": 1, "limit": limit}).to_string()
}

#[test]
fn resume_restores_only_retained_reads_that_still_match_the_full_file() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["old.txt", "same.txt", "changed.txt"] {
        std::fs::write(dir.path().join(name), "first line\nsecond line\n").unwrap();
    }
    let f = fake();
    f.push(Ok(tool_answer("old", "Read", &read_args("old.txt", 1))));
    f.push(Ok(text_answer("Old file read.")));
    f.push(Ok(answer(&[
        call_chunk(0, Some("same"), Some("Read"), &read_args("same.txt", 1)),
        call_chunk(
            1,
            Some("changed"),
            Some("Read"),
            &read_args("changed.txt", 1),
        ),
        finish_chunk("tool_calls"),
    ])));
    f.push(Ok(text_answer("New files read.")));
    let p = keyless(&f);
    let registry = Registry::standard();
    let mut w = writer(dir.path());
    let path = w.path().to_path_buf();
    let mut session = Session::new(
        &p,
        &registry,
        config(32_768),
        dir.path().into(),
        Some(w),
        Masker::none(),
    );
    session.run("Read old.", &cancel(), &mut |_| {});
    session.run("Read the other two.", &cancel(), &mut |_| {});
    drop(session);
    w = Writer::append_to(&path, Masker::none()).unwrap();
    w.append(
        10,
        Line::Compaction {
            summary: "Old file was read.".into(),
            up_to: Some("a1-2".into()),
            upto: None,
            before: None,
            after: None,
        },
    )
    .unwrap();
    let lines = transcript::read(&path).unwrap();
    std::fs::write(
        dir.path().join("changed.txt"),
        "first line\nchanged second line\n",
    )
    .unwrap();

    let mut chunks = Vec::new();
    for (index, name) in ["old.txt", "same.txt", "changed.txt"].iter().enumerate() {
        chunks.push(call_chunk(
            index as u64,
            Some(name),
            Some("Write"),
            &json!({
                "file_path": name, "content": "written",
            })
            .to_string(),
        ));
    }
    chunks.push(finish_chunk("tool_calls"));
    f.push(Ok(answer(&chunks)));
    f.push(Ok(text_answer("Done.")));
    let prompter = TerminalPrompter::new(Box::new(Cursor::new(b"y\ny\ny\n")), Box::new(io::sink()));
    let mut resumed = Session::new(
        &p,
        &registry,
        config(32_768),
        dir.path().into(),
        Some(w),
        Masker::none(),
    )
    .with_permissions(Permissions::new(Mode::Ask, Some(Arc::new(prompter))));
    resumed.resume(&lines);
    let mut refused = Vec::new();
    let outcome = resumed.run("Write all three.", &cancel(), &mut |event| {
        if let Event::ToolResult {
            id,
            content,
            error: true,
        } = event
        {
            assert!(content.contains("Read it first"));
            refused.push(id.to_string());
        }
    });
    assert_eq!(outcome.stop, Stop::Done);
    assert_eq!(refused, ["old.txt", "changed.txt"]);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("same.txt")).unwrap(),
        "written"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("changed.txt")).unwrap(),
        "first line\nchanged second line\n"
    );
}

#[derive(Clone, Default)]
struct Output(Arc<Mutex<Vec<u8>>>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn terminal(f: Arc<ScriptedStream>, input: &'static str, interactive: bool) -> String {
    let (send, result) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let dir = tempfile::tempdir().unwrap();
        let output = Output::default();
        let mut deps = Deps {
            env: Box::new(MapEnv::default()),
            http: f,
            cancel: cancel(),
            default_home: dir.path().into(),
            retry: Some(vec![]),
            interactive,
            vault: None,
            terminal: Some((Box::new(Cursor::new(input)), Box::new(output.clone()))),
        };
        let args = [
            dir.path().to_str().unwrap(),
            "--base-url",
            "http://127.0.0.1:1/v1",
            "--model",
            "q",
            "--no-instructions",
        ]
        .map(str::to_string);
        let code = cli::run(&args, &mut deps, &mut io::sink(), &mut io::sink());
        let screen = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
        send.send((code, screen)).unwrap();
    });
    let (code, screen) = result.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(code, 0);
    screen
}

#[test]
fn repl_compact_sends_the_focus_and_uses_the_summary_in_the_next_turn() {
    let f = fake();
    f.push(Ok(models(131_072)));
    f.push(Ok(text_answer("First answer.")));
    f.push(Ok(text_answer("Short summary.")));
    f.push(Ok(text_answer("Next answer.")));
    let screen = terminal(
        f.clone(),
        "first question\n/compact\tkeep the parser details\nnext question\n/exit\n",
        false,
    );
    assert!(screen.contains("Conversation compacted."), "{screen}");
    assert!(screen.contains("Next answer."), "{screen}");
    assert!(!screen.contains("context "));
    let summary = body(&f, 2);
    assert!(summary.get("tools").is_none());
    assert!(summary["messages"][0]["content"]
        .as_str()
        .unwrap()
        .ends_with("User's focus: keep the parser details"));
    let next = body(&f, 3);
    let told = next["messages"][1]["content"].as_str().unwrap();
    assert!(
        told.starts_with("Summary of the earlier conversation:\nShort summary.\n\nFolder: "),
        "{told}"
    );
    assert_eq!(next["messages"][2]["content"], "First answer.");
}

#[test]
fn compaction_takes_a_summary_without_an_end_mark_only_from_a_server_that_never_sends_one() {
    let closed = |text: &str| ScriptedAnswer::new(200, &format!("data: {}\n\n", text_chunk(text)));
    for (first, compacted) in [
        (closed("First answer."), true),
        (text_answer("First answer."), false),
    ] {
        let f = fake();
        f.push(Ok(models(131_072)));
        f.push(Ok(first));
        f.push(Ok(closed("Short summary.")));
        let screen = terminal(f, "first question\n/compact\n/exit\n", false);
        assert_eq!(
            screen.contains("Conversation compacted."),
            compacted,
            "{screen}"
        );
    }
}

#[test]
fn the_interactive_meter_prints_one_dim_line_after_a_turn() {
    let f = fake();
    f.push(Ok(models(131_072)));
    f.push(Ok(answer(&[
        text_chunk("Done."),
        finish_chunk("stop"),
        usage_chunk(54_000, 13),
    ])));
    let screen = terminal(f, "question\n", true);
    assert_eq!(
        screen.matches("\x1b[2mcontext 41% of 128k\x1b[0m").count(),
        1,
        "{screen}"
    );
}

#[test]
fn an_ollama_server_warns_once_about_the_default_served_context() {
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(200, r#"{"version":"0.6.0"}"#)));
    f.push(Ok(text_answer("First.")));
    f.push(Ok(text_answer("Second.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let mut session = Session::new(
        &p,
        &registry,
        config(131_072),
        dir.path().into(),
        None,
        Masker::none(),
    );
    let prompt = "large prompt ".repeat(1600);
    let mut warnings = Vec::new();
    for _ in 0..2 {
        let out = session.run(&prompt, &cancel(), &mut |event| {
            if let Event::Note {
                kind: "ollama_context",
                text,
            } = event
            {
                warnings.push(text.to_string());
            }
        });
        assert_eq!(out.stop, Stop::Done);
    }
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("default context of 4096 tokens"));
    assert_eq!(f.requests()[0].url, "http://127.0.0.1:8000/api/version");
}

#[test]
fn ollama_uses_the_reported_context_when_available() {
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(
        200,
        r#"{"version":"0.6.0","num_ctx":2048}"#,
    )));
    f.push(Ok(text_answer("Done.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let mut session = Session::new(
        &p,
        &registry,
        config(2048),
        dir.path().into(),
        None,
        Masker::none(),
    );
    let mut warning = String::new();
    let result = session.run(&"word ".repeat(1800), &cancel(), &mut |event| {
        if let Event::Note {
            kind: "ollama_context",
            text,
        } = event
        {
            warning = text.into();
        }
    });
    assert_eq!(result.stop, Stop::Done);
    assert!(
        warning.contains("served context of 2048 tokens"),
        "{warning}"
    );
}

#[test]
fn json_and_stream_json_results_include_the_context_meter() {
    let dir = tempfile::tempdir().unwrap();
    for format in ["json", "stream-json"] {
        let f = fake();
        f.push(Ok(answer(&[
            text_chunk("Done"),
            finish_chunk("stop"),
            usage_chunk(200, 2),
        ])));
        let mut deps = Deps {
            env: Box::new(MapEnv::default()),
            http: f,
            cancel: cancel(),
            default_home: dir.path().into(),
            retry: Some(vec![]),
            interactive: false,
            vault: None,
            terminal: None,
        };
        let args = [
            dir.path().to_str().unwrap(),
            "-p",
            "Question",
            "--base-url",
            "http://127.0.0.1:1/v1",
            "--model",
            "q",
            "--tools",
            "off",
            "--no-instructions",
            "--timeout",
            "3",
            "--output-format",
            format,
        ]
        .map(str::to_string);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(
            cli::run(&args, &mut deps, &mut out, &mut err),
            0,
            "{}",
            String::from_utf8_lossy(&err)
        );
        let output = String::from_utf8(out).unwrap();
        let result: Value = serde_json::from_str(output.lines().last().unwrap()).unwrap();
        assert_eq!(result["context"], json!({"used": 201, "window": 32768}));
    }
}
