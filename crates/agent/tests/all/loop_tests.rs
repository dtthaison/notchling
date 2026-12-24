#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::catalog::{probe, ToolSupport, ToolsMode};
use notchling_agent::provider::ToolSpec;
use notchling_agent::run::{Config, Event, Outcome, Session, Stop};
use notchling_agent::secrets::Masker;
use notchling_agent::tools::echo::Echo;
use notchling_agent::tools::{Registry, Tool, ToolContext, ToolOutput};
use notchling_agent::transcript::{self, Line, Meta, Writer};
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;

fn config(tools: ToolsMode) -> Config {
    Config {
        model: "qwen".into(),
        system: "system".into(),
        max_steps: 10,
        max_budget_tokens: None,
        tools,
        window: 32768,
        source: "oneshot".into(),
        context: "Folder: /x".into(),
    }
}

fn session<'a>(
    f: &'a Arc<ScriptedStream>,
    registry: &'a Registry,
    cfg: Config,
    writer: Option<Writer>,
) -> (Session<'a>, &'a notchling_agent::provider::openai::OpenAi) {
    let p: &'static notchling_agent::provider::openai::OpenAi = Box::leak(Box::new(keyless(f)));
    (
        Session::new(
            p,
            registry,
            cfg,
            std::env::temp_dir(),
            writer,
            Masker::none(),
        ),
        p,
    )
}

fn echo() -> Registry {
    Registry::new().with(Box::new(Echo))
}

fn go(s: &mut Session, prompt: &str) -> (Outcome, Vec<String>) {
    let mut seen = Vec::new();
    let out = s.run(prompt, &cancel(), &mut |e| match e {
        Event::Text(t) => seen.push(format!("text:{t}")),
        Event::ToolUse { name, .. } => seen.push(format!("use:{name}")),
        Event::ToolResult { content, error, .. } => seen.push(format!("result:{content}:{error}")),
        Event::Note { kind, .. } => seen.push(format!("note:{kind}")),
        _ => {}
    });
    (out, seen)
}

fn bodies(f: &Arc<ScriptedStream>) -> Vec<Value> {
    f.requests()
        .iter()
        .map(|r| serde_json::from_slice(r.body.as_ref().unwrap()).unwrap())
        .collect()
}

#[test]
fn a_tool_round_trip_ends_with_the_answer_and_adds_up_the_tokens() {
    let f = fake();
    f.push(Ok(tool_answer("c1", "Echo", r#"{"text":"pong"}"#)));
    f.push(Ok(text_answer("It said pong.")));
    let reg = echo();
    let (mut s, _) = session(&f, &reg, config(ToolsMode::Auto), None);
    let (out, seen) = go(&mut s, "say pong");
    assert_eq!(out.stop, Stop::Done);
    assert_eq!(out.text, "It said pong.");
    assert_eq!(out.steps, 2);
    assert_eq!((out.usage.input, out.usage.output), (30, 8));
    assert_eq!(
        seen,
        ["use:Echo", "result:pong:false", "text:It said pong."]
    );
    let second = &bodies(&f)[1];
    let roles: Vec<&str> = second["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool"]);
    assert_eq!(second["messages"][3]["tool_call_id"], "c1");
    assert!(second["messages"][1]["content"]
        .as_str()
        .unwrap()
        .starts_with("Folder: /x"));
}

#[test]
fn the_same_call_a_third_time_stops_the_turn() {
    let f = fake();
    for i in 0..3 {
        f.push(Ok(tool_answer(
            &format!("c{i}"),
            "Echo",
            r#"{"text":"same"}"#,
        )));
    }
    f.push(Ok(text_answer("never asked")));
    let reg = echo();
    let (mut s, _) = session(&f, &reg, config(ToolsMode::Auto), None);
    let (out, seen) = go(&mut s, "loop");
    assert_eq!(out.stop, Stop::Loop);
    assert_eq!(out.steps, 3);
    assert_eq!(f.requests().len(), 3);
    assert!(seen
        .last()
        .unwrap()
        .contains("the same call came three times"));
}

#[test]
fn the_step_limit_and_the_token_budget_stop_the_loop() {
    let f = fake();
    for i in 0..5 {
        f.push(Ok(tool_answer(
            &format!("c{i}"),
            "Echo",
            &format!(r#"{{"text":"{i}"}}"#),
        )));
    }
    let reg = echo();
    let mut cfg = config(ToolsMode::Auto);
    cfg.max_steps = 2;
    let (mut s, _) = session(&f, &reg, cfg, None);
    let (out, _) = go(&mut s, "x");
    assert_eq!((out.stop, out.steps), (Stop::MaxSteps, 2));

    let f = fake();
    for i in 0..5 {
        f.push(Ok(tool_answer(
            &format!("c{i}"),
            "Echo",
            &format!(r#"{{"text":"{i}"}}"#),
        )));
    }
    let mut cfg = config(ToolsMode::Auto);
    cfg.max_budget_tokens = Some(30);
    let (mut s, _) = session(&f, &reg, cfg, None);
    let (out, _) = go(&mut s, "x");
    assert_eq!((out.stop, out.steps), (Stop::Budget, 2));
}

#[test]
fn a_400_about_tools_turns_tools_off_and_asks_again_without_them() {
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(
        400,
        r#"{"error":{"message":"tools are not supported"}}"#,
    )));
    f.push(Ok(text_answer("Plain answer.")));
    let reg = echo();
    let (mut s, _) = session(&f, &reg, config(ToolsMode::Auto), None);
    let (out, seen) = go(&mut s, "hi");
    assert_eq!(out.stop, Stop::Done);
    assert!(out.tools_off && s.tools_off());
    assert_eq!(out.steps, 1);
    assert_eq!(seen[0], "note:tools_off");
    let b = bodies(&f);
    assert!(b[0].get("tools").is_some());
    assert!(b[1].get("tools").is_none());
    assert!(b[1]["messages"][0]["content"]
        .as_str()
        .unwrap()
        .contains("no tools"));
    let (out, _) = {
        f.push(Ok(text_answer("again")));
        go(&mut s, "more")
    };
    assert_eq!(out.stop, Stop::Done);
    assert!(bodies(&f)[2].get("tools").is_none());
}

#[test]
fn with_tools_forced_native_a_tools_error_is_an_error() {
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(
        400,
        r#"{"error":{"message":"tools are not supported"}}"#,
    )));
    let reg = echo();
    let (mut s, _) = session(&f, &reg, config(ToolsMode::Native), None);
    let (out, _) = go(&mut s, "hi");
    assert_eq!(out.stop, Stop::Error);
    assert!(out.error.unwrap().contains("tools"));
}

#[test]
fn an_unknown_tool_and_bad_arguments_go_back_as_errors_and_the_loop_goes_on() {
    let f = fake();
    f.push(Ok(tool_answer("c1", "Nope", "{}")));
    f.push(Ok(tool_answer("c2", "Echo", "{not json")));
    f.push(Ok(text_answer("done")));
    let reg = echo();
    let (mut s, _) = session(&f, &reg, config(ToolsMode::Auto), None);
    let (out, seen) = go(&mut s, "x");
    assert_eq!(out.stop, Stop::Done);
    assert!(seen
        .iter()
        .any(|l| l == "result:There is no tool named Nope.:true"));
    assert!(seen
        .iter()
        .any(|l| l.contains("not valid JSON") && l.ends_with(":true")));
}

#[test]
fn a_stop_keeps_the_partial_text_and_gives_waiting_calls_a_result() {
    let f = fake();
    f.push(Ok(tool_answer("c1", "Echo", r#"{"text":"a"}"#)));
    let reg = echo();
    let (mut s, _) = session(&f, &reg, config(ToolsMode::Auto), None);
    let c = cancel();
    let c2 = c.clone();
    let out = s.run("x", &c, &mut |e| {
        if let Event::ToolUse { .. } = e {
            c2.store(true, Ordering::SeqCst);
        }
    });
    assert_eq!(out.stop, Stop::Interrupted);
    assert_eq!(f.requests().len(), 1);
}

struct Shout;

impl Tool for Shout {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Leak".into(),
            description: "d".into(),
            parameters: json!({"type": "object"}),
        }
    }

    fn read_only(&self) -> bool {
        true
    }

    fn run(&self, _i: &Value, _c: &ToolContext) -> ToolOutput {
        ToolOutput::ok(&format!("the key is {KEY}"))
    }
}

#[test]
fn the_transcript_has_every_line_in_order_and_hides_the_key() {
    let home = temp("loop");
    let masker = Masker::of(&[KEY]);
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
    let writer = Writer::create(&home, meta, 1_796_380_800_000, masker.clone()).unwrap();
    let path = writer.path().to_path_buf();
    let f = fake();
    f.push(Ok(tool_answer("c1", "Leak", "{}")));
    f.push(Ok(text_answer(&format!("saw {KEY}"))));
    let reg = Registry::new().with(Box::new(Shout));
    let p: &'static _ = Box::leak(Box::new(keyless(&f)));
    let mut s = Session::new(
        p,
        &reg,
        config(ToolsMode::Auto),
        home.clone(),
        Some(writer),
        masker,
    );
    let (out, seen) = go(&mut s, &format!("my key is {KEY}"));
    assert!(!out.text.contains(KEY) && out.text.contains("***"));
    assert!(seen.iter().all(|l| !l.contains(KEY)));
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(!raw.contains(KEY), "{raw}");
    assert!(path.to_str().unwrap().contains("/sessions/2026/12/04/"));
    let kinds: Vec<&str> = raw
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["t"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .map(|k| &*Box::leak(k.into_boxed_str()))
        .collect();
    assert_eq!(
        kinds,
        [
            "meta",
            "user",
            "turn_start",
            "assistant",
            "usage",
            "tool_result",
            "assistant",
            "usage",
            "turn_end"
        ]
    );
    let records = transcript::read(&path).unwrap();
    assert!(
        matches!(records.last().unwrap().line, Line::TurnEnd { ref reason, .. } if reason == "done")
    );
    let schema = schema::load();
    for line in raw.lines() {
        let v: Value = serde_json::from_str(line).unwrap();
        schema::check(&schema, &schema, &v, "line").unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn the_probe_tells_native_text_and_no_tools_apart() {
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(
        200,
        r#"{"data":[{"id":"qwen","max_model_len":65536}]}"#,
    )));
    f.push(Ok(tool_answer("p", "probe_ping", r#"{"value":1}"#)));
    let r = probe(&keyless(&f), "qwen", &cancel()).unwrap();
    assert_eq!(r.tools, ToolSupport::Native);
    assert!(r.streams_tool_deltas && r.usage);
    assert_eq!(r.context, Some(65536));
    assert_eq!(r.tools_mode(), ToolsMode::Native);

    let f = fake();
    f.push(Ok(ScriptedAnswer::new(404, "no")));
    f.push(Ok(answer(&[
        text_chunk("<tool_call>{\"name\":\"probe_ping\"}</tool_call>"),
        finish_chunk("stop"),
    ])));
    let r = probe(&keyless(&f), "qwen", &cancel()).unwrap();
    assert_eq!(r.tools, ToolSupport::Text);
    assert_eq!(r.context, None);

    let f = fake();
    f.push(Ok(ScriptedAnswer::new(200, r#"{"data":[]}"#)));
    f.push(Ok(ScriptedAnswer::new(
        400,
        r#"{"error":{"message":"tools unsupported"}}"#,
    )));
    let r = probe(&keyless(&f), "qwen", &cancel()).unwrap();
    assert_eq!(r.tools, ToolSupport::Off);
    assert!(r.note.as_ref().unwrap().contains("--tool-call-parser"));
    assert_eq!(r.to_json()["tools"], "off");
}

#[test]
fn the_registry_finds_tools_whatever_the_case() {
    let reg = echo();
    assert!(reg.get("echo").is_some() && reg.get("ECHO").is_some() && reg.get("x").is_none());
    assert_eq!(reg.specs().len(), 1);
}

#[test]
fn two_calls_with_the_same_id_get_different_ids_and_different_spill_files() {
    let f = fake();
    let big = |c: char| format!("{}\n", c.to_string().repeat(100)).repeat(700);
    for c in ['a', 'b'] {
        if c == 'b' {
            f.push(Ok(ScriptedAnswer::new(404, "")));
        }
        let args = json!({"text": big(c)}).to_string();
        f.push(Ok(answer(&[
            call_chunk(0, Some("c1"), Some("Echo"), &args),
            finish_chunk("tool_calls"),
        ])));
    }
    f.push(Ok(text_answer("done")));
    let registry = echo();
    let id = format!("dup-spill-{}", std::process::id());
    let cfg = Config {
        window: 262_144,
        ..config(ToolsMode::Native)
    };
    let (s, _) = session(&f, &registry, cfg, None);
    let mut s = s.with_id(&id);
    let (mut ids, mut contents) = (Vec::new(), Vec::new());
    let out = s.run("go", &cancel(), &mut |e| {
        if let Event::ToolResult { id, content, .. } = e {
            ids.push(id.to_string());
            contents.push(content.to_string());
        }
    });
    assert_eq!(out.stop, Stop::Done, "{:?}", out.error);
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    let path_of = |c: &str| {
        let rest = c.split("The full output is in ").nth(1).unwrap();
        rest.split("; search").next().unwrap().to_string()
    };
    let (p0, p1) = (path_of(&contents[0]), path_of(&contents[1]));
    assert_ne!(p0, p1);
    assert!(std::fs::read_to_string(&p0).unwrap().starts_with('a'));
    assert!(std::fs::read_to_string(&p1).unwrap().starts_with('b'));
    let _ = std::fs::remove_dir_all(std::path::Path::new(&p0).parent().unwrap());
}

#[test]
fn with_tools_off_a_tool_call_the_model_sends_anyway_is_never_run() {
    let f = fake();
    f.push(Ok(tool_answer("c1", "Echo", r#"{"text":"pong"}"#)));
    f.push(Ok(text_answer("Plain answer.")));
    let reg = echo();
    let (mut s, _) = session(&f, &reg, config(ToolsMode::Off), None);
    let (out, seen) = go(&mut s, "say pong");
    assert_eq!(out.stop, Stop::Done);
    assert_eq!(out.text, "Plain answer.");
    assert!(
        !seen.iter().any(|line| line == "result:pong:false"),
        "{seen:?}"
    );
    assert!(
        seen.iter().any(|line| line.starts_with("result:")
            && line.contains("no tools")
            && line.ends_with(":true")),
        "{seen:?}"
    );
    assert!(bodies(&f).iter().all(|body| body.get("tools").is_none()));
}

fn cut_answer(text: &str) -> ScriptedAnswer {
    ScriptedAnswer::split(200, &format!("data: {}\n\n", text_chunk(text)), 7)
}

fn length_answer(text: &str) -> ScriptedAnswer {
    answer(&[text_chunk(text), finish_chunk("length"), usage_chunk(10, 3)])
}

#[test]
fn an_isolated_run_takes_only_an_answer_that_ended_with_a_stop() {
    for (answer, ends) in [
        (cut_answer("{\"source\":\"x\"}"), false),
        (length_answer("{\"source\":\"x\"}"), false),
        (text_answer("{\"source\":\"x\"}"), true),
    ] {
        let f = fake();
        f.push(Ok(answer));
        let reg = echo();
        let (s, _) = session(&f, &reg, config(ToolsMode::Off), None);
        let mut s = s.with_isolated(true);
        let (out, _) = go(&mut s, "write it");
        assert_eq!(
            out.stop == Stop::Done,
            ends,
            "{:?} {:?}",
            out.stop,
            out.error
        );
        assert_eq!(out.error.is_some(), !ends);
    }
}

#[test]
fn a_run_that_is_not_isolated_keeps_a_cut_answer() {
    let f = fake();
    f.push(Ok(length_answer("partial")));
    let reg = echo();
    let (mut s, _) = session(&f, &reg, config(ToolsMode::Off), None);
    let (out, _) = go(&mut s, "write it");
    assert_eq!((out.stop, out.text.as_str()), (Stop::Done, "partial"));
}
