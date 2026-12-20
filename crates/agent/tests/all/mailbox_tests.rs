use crate::common;

use common::*;
use notchling_agent::catalog::ToolsMode;
use notchling_agent::model_options::Effort;
use notchling_agent::permission::{Mode, Permissions};
use notchling_agent::provider::ToolSpec;
use notchling_agent::run::{Config, Event, Mailbox, Outcome, Session, Stop};
use notchling_agent::secrets::Masker;
use notchling_agent::tools::write::Write;
use notchling_agent::tools::{Registry, Tool, ToolContext, ToolOutput};
use notchling_agent::transcript::{self, Line, Meta, Writer};
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

type Act = Box<dyn Fn(&Mailbox) -> String + Send + Sync>;

struct Acting {
    mailbox: Arc<Mutex<Option<Mailbox>>>,
    act: Act,
}

impl Tool for Acting {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Act".into(),
            description: "d".into(),
            parameters: json!({"type": "object"}),
        }
    }

    fn read_only(&self) -> bool {
        true
    }

    fn run(&self, _i: &Value, _c: &ToolContext) -> ToolOutput {
        let guard = self.mailbox.lock().unwrap();
        let mailbox = guard.as_ref().expect("the mailbox is set before the run");
        ToolOutput::ok(&(self.act)(mailbox))
    }
}

struct Rig {
    session: Session<'static>,
    fake: Arc<ScriptedStream>,
    path: PathBuf,
    mailbox: Mailbox,
    _home: Temp,
}

fn rig(model: &str, act: Act) -> Rig {
    rig_mode(model, act, Mode::Ask)
}

fn rig_mode(model: &str, act: Act, mode: Mode) -> Rig {
    let home = temp("mailbox");
    let meta = Meta {
        id: "s1".into(),
        cwd: "/x".into(),
        endpoint: "e".into(),
        host: String::new(),
        api: "openai".into(),
        model: model.into(),
        mode: "ask".into(),
        network: false,
        sandbox: "none".into(),
        tool_calls: "auto".into(),
        profile: "full".into(),
        parent: None,
        agent: "0".into(),
        instructions: Vec::new(),
    };
    let writer = Writer::create(&home, meta, 1_796_380_800_000, Masker::none()).unwrap();
    let path = writer.path().to_path_buf();
    let fake = fake();
    let slot = Arc::new(Mutex::new(None));
    let registry: &'static Registry = Box::leak(Box::new(
        Registry::new()
            .with(Box::new(Acting {
                mailbox: slot.clone(),
                act,
            }))
            .with(Box::new(Write)),
    ));
    let provider: &'static _ = Box::leak(Box::new(keyless(&fake)));
    let config = Config {
        model: model.into(),
        system: "system".into(),
        max_steps: 10,
        max_budget_tokens: None,
        tools: ToolsMode::Auto,
        window: 32768,
        source: "notchling".into(),
        context: String::new(),
    };
    let session = Session::new(
        provider,
        registry,
        config,
        std::env::temp_dir(),
        Some(writer),
        Masker::none(),
    )
    .with_permissions(Permissions::headless(mode));
    let mailbox = session.mailbox();
    *slot.lock().unwrap() = Some(mailbox.clone());
    Rig {
        session,
        fake,
        path,
        mailbox,
        _home: home,
    }
}

fn go(rig: &mut Rig, prompt: &str) -> Outcome {
    rig.session.run(prompt, &cancel(), &mut |_: Event| {})
}

fn bodies(f: &Arc<ScriptedStream>) -> Vec<Value> {
    f.requests()
        .iter()
        .map(|r| serde_json::from_slice(r.body.as_ref().unwrap()).unwrap())
        .collect()
}

fn last_messages(body: &Value) -> Vec<(String, String)> {
    body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["role"].as_str().unwrap().to_string(),
                m["content"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect()
}

fn lines(path: &Path) -> Vec<Line> {
    transcript::read(path)
        .unwrap()
        .into_iter()
        .map(|r| r.line)
        .collect()
}

fn kinds(path: &Path) -> Vec<String> {
    lines(path)
        .iter()
        .map(|l| match l {
            Line::Meta(_) => "meta",
            Line::Queued { .. } => "queued",
            Line::User { .. } => "user",
            Line::Dropped { .. } => "dropped",
            Line::TurnStart { .. } => "turn_start",
            Line::Assistant { .. } => "assistant",
            Line::Permission { .. } => "permission",
            Line::ToolResult { .. } => "tool_result",
            Line::Usage { .. } => "usage",
            Line::TurnEnd { .. } => "turn_end",
            Line::Config { .. } => "config",
            _ => "other",
        })
        .map(String::from)
        .collect()
}

fn once(act: impl Fn(&Mailbox) -> String + Send + Sync + 'static) -> Act {
    Box::new(act)
}

fn script_tool_then_text(rig: &Rig) {
    rig.fake.push(Ok(tool_answer("c1", "Act", "{}")));
    rig.fake.push(Ok(text_answer("done")));
}

fn at(kinds: &[String], kind: &str, nth: usize) -> usize {
    kinds
        .iter()
        .enumerate()
        .filter(|(_, k)| k.as_str() == kind)
        .nth(nth)
        .map(|(i, _)| i)
        .unwrap_or_else(|| panic!("no {kind} #{nth} in {kinds:?}"))
}

fn user_lines(path: &Path) -> Vec<(String, String, Option<String>)> {
    lines(path)
        .into_iter()
        .filter_map(|l| match l {
            Line::User {
                id, source, outbox, ..
            } => Some((id, source, outbox)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_steer_joins_the_turn_after_the_tool_result_and_before_the_next_call() {
    let mut r = rig(
        "qwen",
        once(|m| format!("sent {}", m.steer("change course", "notchling", Some("o1")))),
    );
    script_tool_then_text(&r);
    let out = go(&mut r, "start");
    assert_eq!(out.stop, Stop::Done);
    assert_eq!(out.steps, 2);
    let second = last_messages(&bodies(&r.fake)[1]);
    let roles: Vec<&str> = second.iter().map(|(role, _)| role.as_str()).collect();
    assert_eq!(roles, ["system", "user", "assistant", "tool", "user"]);
    assert_eq!(second[3].1, "sent q1");
    assert_eq!(second[4].1, "change course");
    let k = kinds(&r.path);
    assert!(at(&k, "queued", 0) < at(&k, "tool_result", 0));
    assert!(at(&k, "tool_result", 0) < at(&k, "user", 1));
    assert!(at(&k, "user", 1) < at(&k, "assistant", 1));
    assert_eq!(
        user_lines(&r.path)[1],
        ("q1".into(), "notchling".into(), Some("o1".into()))
    );
    assert!(r.mailbox.pending().is_empty());
    assert!(!r.mailbox.take_back("q1"));
}

#[test]
fn a_queued_message_waits_and_runs_as_the_next_turn() {
    let mut r = rig(
        "qwen",
        once(|m| format!("sent {}", m.queue("then this", "notchling", Some("o7")))),
    );
    script_tool_then_text(&r);
    let out = go(&mut r, "start");
    assert_eq!(out.stop, Stop::Done);
    let second = last_messages(&bodies(&r.fake)[1]);
    assert_eq!(second.len(), 4);
    assert_eq!(r.mailbox.pending().len(), 1);
    r.fake.push(Ok(text_answer("second answer")));
    let next = r
        .session
        .run_next(&cancel(), &mut |_: Event| {})
        .expect("a queued message runs");
    assert_eq!(next.text, "second answer");
    let third = last_messages(&bodies(&r.fake)[2]);
    assert_eq!(
        third.last().unwrap(),
        &("user".to_string(), "then this".to_string())
    );
    assert_eq!(r.session.turns(), 2);
    assert_eq!(
        user_lines(&r.path)[1],
        ("q1".into(), "notchling".into(), Some("o7".into()))
    );
    let k = kinds(&r.path);
    assert!(at(&k, "queued", 0) < at(&k, "turn_end", 0));
    assert!(at(&k, "turn_end", 0) < at(&k, "user", 1));
    assert!(r.session.run_next(&cancel(), &mut |_: Event| {}).is_none());
}

#[test]
fn promote_turns_a_queued_message_into_a_steer() {
    let mut r = rig(
        "qwen",
        once(|m| {
            let id = m.queue("sooner", "notchling", None);
            format!("{}", m.promote(&id))
        }),
    );
    script_tool_then_text(&r);
    go(&mut r, "start");
    let second = last_messages(&bodies(&r.fake)[1]);
    assert_eq!(second[3].1, "true");
    assert_eq!(second[4], ("user".to_string(), "sooner".to_string()));
    assert!(!r.mailbox.promote("q1"));
}

#[test]
fn a_message_taken_back_before_delivery_never_reaches_the_model() {
    let mut r = rig(
        "qwen",
        once(|m| {
            let id = m.steer("never mind", "notchling", Some("o2"));
            format!("{}", m.take_back(&id))
        }),
    );
    script_tool_then_text(&r);
    go(&mut r, "start");
    let second = last_messages(&bodies(&r.fake)[1]);
    assert_eq!(second.len(), 4);
    assert_eq!(second[3].1, "true");
    assert!(bodies(&r.fake)
        .iter()
        .all(|b| !b.to_string().contains("never mind")));
    let dropped: Vec<_> = lines(&r.path)
        .into_iter()
        .filter_map(|l| match l {
            Line::Dropped { id, reason } => Some((id, reason)),
            _ => None,
        })
        .collect();
    assert_eq!(dropped, [("q1".to_string(), "taken_back".to_string())]);
    assert_eq!(user_lines(&r.path).len(), 1);
    assert!(r.session.run_next(&cancel(), &mut |_: Event| {}).is_none());
    assert!(!r.mailbox.take_back("q1"));
}

#[test]
fn a_message_taken_back_after_delivery_stays_delivered() {
    let mut r = rig("qwen", once(|m| m.steer("do this", "notchling", None)));
    script_tool_then_text(&r);
    go(&mut r, "start");
    assert!(!r.mailbox.take_back("q1"));
    assert!(!lines(&r.path)
        .iter()
        .any(|l| matches!(l, Line::Dropped { .. })));
    assert_eq!(user_lines(&r.path)[1].0, "q1");
}

#[test]
fn stopping_drops_what_was_never_delivered() {
    let r = rig("qwen", once(|_| String::new()));
    let a = r.mailbox.queue("one", "notchling", None);
    let b = r.mailbox.steer("two", "notchling", None);
    assert_eq!(r.mailbox.drop_all("stopped"), [a, b]);
    assert!(r.mailbox.pending().is_empty());
    let reasons: Vec<_> = lines(&r.path)
        .into_iter()
        .filter_map(|l| match l {
            Line::Dropped { reason, .. } => Some(reason),
            _ => None,
        })
        .collect();
    assert_eq!(reasons, ["stopped", "stopped"]);
}

#[test]
fn a_model_change_in_a_turn_writes_config_and_the_next_request_uses_it() {
    let mut r = rig(
        "qwen",
        once(|m| format!("{:?}", m.set_model("other").is_ok())),
    );
    script_tool_then_text(&r);
    go(&mut r, "start");
    let sent = bodies(&r.fake);
    assert_eq!(sent[0]["model"], "qwen");
    assert_eq!(sent[1]["model"], "other");
    assert_eq!(r.session.model(), "other");
    let configs: Vec<_> = lines(&r.path)
        .into_iter()
        .filter_map(|l| match l {
            Line::Config { model, .. } => Some(model),
            _ => None,
        })
        .collect();
    assert_eq!(configs, [Some("other".to_string())]);
    let k = kinds(&r.path);
    assert!(at(&k, "tool_result", 0) < at(&k, "config", 0));
    assert!(at(&k, "config", 0) < at(&k, "assistant", 1));
}

#[test]
fn a_model_change_between_turns_writes_config_at_once() {
    let mut r = rig("qwen", once(|_| String::new()));
    r.mailbox.set_model("other").unwrap();
    assert!(kinds(&r.path).contains(&"config".to_string()));
    r.fake.push(Ok(text_answer("hi")));
    go(&mut r, "hello");
    assert_eq!(bodies(&r.fake)[0]["model"], "other");
    let k = kinds(&r.path);
    assert_eq!(k.iter().filter(|k| *k == "config").count(), 1);
    assert!(at(&k, "config", 0) < at(&k, "turn_start", 0));
}

#[test]
fn a_model_that_is_not_in_the_endpoints_list_is_refused() {
    let r = rig("qwen", once(|_| String::new()));
    r.mailbox.set_models(vec!["qwen".into(), "other".into()]);
    let error = r.mailbox.set_model("ghost").unwrap_err();
    assert!(error.contains("ghost"), "{error}");
    assert!(r.mailbox.set_model("other").is_ok());
    let configs = kinds(&r.path).iter().filter(|k| *k == "config").count();
    assert_eq!(configs, 1);
}

#[test]
fn the_models_list_comes_from_the_endpoint() {
    let r = rig("qwen", once(|_| String::new()));
    r.fake.push(Ok(ScriptedAnswer::new(
        200,
        r#"{"data":[{"id":"qwen"},{"id":"other"}]}"#,
    )));
    let cancel = cancel();
    assert_eq!(r.session.load_models(&cancel), ["qwen", "other"]);
    assert!(r.mailbox.set_model("ghost").is_err());
}

#[test]
fn a_mode_change_applies_to_the_next_tool_call_and_full_is_the_users_choice() {
    let mut r = rig(
        "qwen",
        once(|m| format!("{:?}", m.set_mode(Mode::Plan, false).is_ok())),
    );
    script_tool_then_text(&r);
    go(&mut r, "start");
    assert_eq!(r.session.mode(), Mode::Plan);
    let modes: Vec<_> = lines(&r.path)
        .into_iter()
        .filter_map(|l| match l {
            Line::Config { mode, .. } => Some(mode),
            _ => None,
        })
        .collect();
    assert_eq!(modes, [Some("plan".to_string())]);
    assert!(r.mailbox.set_mode(Mode::Full, false).is_err());
    assert!(r.mailbox.set_mode(Mode::Full, true).is_err());
}

#[test]
fn an_effort_change_reaches_the_request_and_the_transcript() {
    let mut r = rig(
        "gpt-oss",
        once(|m| {
            m.set_effort(Effort::High);
            String::new()
        }),
    );
    script_tool_then_text(&r);
    go(&mut r, "start");
    let sent = bodies(&r.fake);
    assert!(sent[0].get("reasoning_effort").is_none());
    assert_eq!(sent[1]["reasoning_effort"], "high");
    assert_eq!(r.session.effort(), Some(Effort::High));
    assert!(lines(&r.path).iter().any(|l| matches!(
        l,
        Line::Config { effort: Some(e), .. } if e == "high"
    )));
}

#[test]
fn a_session_without_mailbox_use_writes_the_same_lines_as_before() {
    let mut r = rig("qwen", once(|_| "ok".into()));
    script_tool_then_text(&r);
    go(&mut r, "start");
    let k = kinds(&r.path);
    assert!(!k.contains(&"queued".to_string()));
    assert!(!k.contains(&"config".to_string()));
    assert!(!k.contains(&"dropped".to_string()));
    assert_eq!(
        user_lines(&r.path),
        [("u1".into(), "notchling".into(), None)]
    );
}

#[test]
fn a_downgrade_to_plan_stops_the_next_call_of_the_same_answer() {
    let target = std::env::temp_dir().join(format!("nl-mailbox-write-{}", std::process::id()));
    let _ = std::fs::remove_file(&target);
    let mut r = rig_mode(
        "qwen",
        once(|m| format!("{:?}", m.set_mode(Mode::Plan, false).is_ok())),
        Mode::Edits,
    );
    let args = json!({"file_path": target.display().to_string(), "content": "x"}).to_string();
    r.fake.push(Ok(answer(&[
        call_chunk(0, Some("c1"), Some("Act"), ""),
        call_chunk(0, None, None, "{}"),
        call_chunk(1, Some("c2"), Some("Write"), ""),
        call_chunk(1, None, None, &args),
        finish_chunk("tool_calls"),
        usage_chunk(20, 5),
    ])));
    r.fake.push(Ok(text_answer("done")));
    go(&mut r, "start");
    let written = target.exists();
    let _ = std::fs::remove_file(&target);
    assert!(!written, "the Write ran after the switch to Plan");
    assert_eq!(r.session.mode(), Mode::Plan);
}

#[test]
fn a_change_made_during_the_last_call_is_logged_applied_and_in_order() {
    let mut r = rig("qwen", once(|_| String::new()));
    r.fake.push(Ok(text_answer("hi")));
    let mailbox = r.mailbox.clone();
    r.session.run("start", &cancel(), &mut |e: Event| {
        if let Event::Text(_) = e {
            mailbox.set_model("late").unwrap();
        }
    });
    assert_eq!(r.session.model(), "late");
    r.mailbox.set_model("later").unwrap();
    r.fake.push(Ok(text_answer("again")));
    go(&mut r, "next");
    assert_eq!(bodies(&r.fake)[1]["model"], "later");
    let models: Vec<_> = lines(&r.path)
        .into_iter()
        .filter_map(|l| match l {
            Line::Config { model, .. } => model,
            _ => None,
        })
        .collect();
    assert_eq!(models, ["late", "later"]);
}

#[test]
fn a_resumed_session_does_not_reuse_a_queued_id() {
    let mut r = rig("qwen", once(|_| String::new()));
    let old = r#"{"v":1,"t":"queued","ts":1,"id":"q4","text":"old","delivery":"queue","source":"notchling"}
{"v":1,"t":"user","ts":2,"id":"q4","text":"old","source":"notchling"}
"#;
    r.session.resume(&transcript::parse_lines(old));
    assert_eq!(r.mailbox.queue("new", "notchling", None), "q5");
}
