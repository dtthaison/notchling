use crate::common;

use common::*;
use notchling_agent::catalog::ToolsMode;
use notchling_agent::run::{
    Config, Event, NetworkWaits, Outcome, Session, Stop, NETWORK_NOTE, NO_END_NOTE,
};
use notchling_agent::secrets::Masker;
use notchling_agent::tools::Registry;
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::Value;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const OFFLINE: &str = "the name lookup failed";

fn config() -> Config {
    Config {
        model: "qwen".into(),
        system: "system".into(),
        max_steps: 10,
        max_budget_tokens: None,
        tools: ToolsMode::Off,
        window: 32768,
        source: "oneshot".into(),
        context: String::new(),
    }
}

fn waits() -> NetworkWaits {
    NetworkWaits {
        delays: vec![Duration::ZERO],
        first_answer: Duration::from_secs(20),
        later: Duration::from_secs(20),
        cuts: 2,
    }
}

fn session(f: &Arc<ScriptedStream>, keyless_here: bool, waits: NetworkWaits) -> Session<'static> {
    let provider = if keyless_here { keyless(f) } else { keyed(f) };
    let p: &'static notchling_agent::provider::openai::OpenAi = Box::leak(Box::new(provider));
    let registry: &'static Registry = Box::leak(Box::new(Registry::new()));
    Session::new(
        p,
        registry,
        config(),
        std::env::temp_dir(),
        None,
        Masker::none(),
    )
    .with_network_waits(waits)
}

fn run(s: &mut Session) -> (Outcome, usize, String) {
    let (mut notes, mut text) = (0, String::new());
    let out = s.run("go", &cancel(), &mut |e| match e {
        Event::Note { kind, .. } if kind == NETWORK_NOTE => notes += 1,
        Event::Text(t) => text.push_str(t),
        _ => {}
    });
    (out, notes, text)
}

fn cut_after(text: &str) -> ScriptedAnswer {
    let mut cut = ScriptedAnswer::new(200, &format!("data: {}\n\n", text_chunk(text)));
    cut.then_error = Some("reset".into());
    cut
}

fn messages(f: &Arc<ScriptedStream>, at: usize) -> Vec<Value> {
    let body = f.requests()[at].body.clone().unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    body["messages"].as_array().unwrap().clone()
}

#[test]
fn a_turn_waits_out_a_lost_network_and_says_so_once() {
    let f = fake();
    for _ in 0..4 {
        f.push(Err(OFFLINE.into()));
    }
    f.push(Ok(text_answer("back")));
    let (out, notes, text) = run(&mut session(&f, false, waits()));
    assert_eq!((out.stop, out.error), (Stop::Done, None));
    assert_eq!((notes, text.as_str(), out.steps), (1, "back", 1));
    assert_eq!(f.requests().len(), 5);
}

#[test]
fn an_answer_cut_part_way_goes_on_from_the_text_already_shown() {
    let f = fake();
    f.push(Ok(cut_after("half ")));
    f.push(Err(OFFLINE.into()));
    f.push(Ok(text_answer("and the rest")));
    let (out, notes, text) = run(&mut session(&f, false, waits()));
    assert_eq!(out.stop, Stop::Done);
    assert_eq!((notes, text.as_str()), (1, "half and the rest"));
    let sent = messages(&f, 2);
    let tail: Vec<(&str, &str)> = sent[sent.len() - 2..]
        .iter()
        .map(|m| (m["role"].as_str().unwrap(), m["content"].as_str().unwrap()))
        .collect();
    assert_eq!(tail[0], ("assistant", "half "));
    assert_eq!(tail[1].0, "user");
    assert!(tail[1].1.contains("Continue exactly where you stopped"));
}

fn closed_after(text: &str) -> ScriptedAnswer {
    ScriptedAnswer::new(200, &format!("data: {}\n\n", text_chunk(text)))
}

fn closed_early(text: &str) -> ScriptedAnswer {
    let mut chunk = text_chunk(text);
    chunk["choices"][0]["finish_reason"] = Value::Null;
    let usage = usage_chunk(100, 5);
    ScriptedAnswer::new(200, &format!("data: {chunk}\n\ndata: {usage}\n\n"))
}

fn no_end_notes(s: &mut Session) -> (Outcome, usize, String) {
    let (mut notes, mut text) = (0, String::new());
    let out = s.run("go", &cancel(), &mut |e| match e {
        Event::Note { kind, .. } if kind == NO_END_NOTE => notes += 1,
        Event::Text(t) => text.push_str(t),
        _ => {}
    });
    (out, notes, text)
}

#[test]
fn an_answer_whose_stream_just_ends_goes_on_from_there() {
    let f = fake();
    f.push(Ok(closed_early("half ")));
    f.push(Ok(text_answer("and the rest")));
    let (out, notes, text) = no_end_notes(&mut session(&f, false, waits()));
    assert_eq!((out.stop, out.error), (Stop::Done, None));
    assert_eq!((notes, text.as_str()), (0, "half and the rest"));
    assert_eq!(out.text, "half and the rest");
    assert_eq!((out.usage.input, out.steps), (110, 2));
    let sent = messages(&f, 1);
    let last = sent.last().unwrap()["content"].as_str().unwrap();
    assert!(last.contains("Continue exactly where you stopped"));
}

#[test]
fn a_server_that_never_marks_the_end_is_never_asked_again_and_said_once() {
    let f = fake();
    for text in ["one", "two"] {
        f.push(Ok(closed_after(text)));
    }
    let mut s = session(&f, false, waits());
    for (expected, said) in [("one", 1), ("two", 0)] {
        let (out, notes, text) = no_end_notes(&mut s);
        assert_eq!((out.stop, notes), (Stop::Done, said));
        assert_eq!((text.as_str(), out.text.as_str()), (expected, expected));
    }
    assert_eq!(f.requests().len(), 2);
}

#[test]
fn a_stream_that_ends_before_the_first_word_is_asked_again() {
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(200, "")));
    f.push(Ok(text_answer("here")));
    let (out, notes, text) = no_end_notes(&mut session(&f, false, waits()));
    assert_eq!((out.stop, notes, text.as_str()), (Stop::Done, 0, "here"));
    assert_eq!((out.text.as_str(), out.steps), ("here", 1));
}

#[test]
fn a_server_that_keeps_closing_early_ends_the_turn() {
    let f = fake();
    for _ in 0..3 {
        f.push(Ok(closed_early("x")));
    }
    let (out, notes, _) = no_end_notes(&mut session(&f, false, waits()));
    assert_eq!((out.stop, notes), (Stop::Error, 0));
    assert!(out.error.unwrap().starts_with("The answer was cut"));
    assert_eq!(f.requests().len(), 3);
}

#[test]
fn a_server_that_marked_an_end_before_is_held_to_it_until_the_model_changes() {
    let f = fake();
    for answer in [
        text_answer("whole"),
        closed_after("half "),
        text_answer("rest"),
    ] {
        f.push(Ok(answer));
    }
    f.push(Ok(closed_after("other model")));
    let mut s = session(&f, false, waits());
    let mailbox = s.mailbox();
    assert_eq!(no_end_notes(&mut s).0.stop, Stop::Done);
    assert_eq!(no_end_notes(&mut s).0.text, "half rest");
    mailbox.set_model("another").unwrap();
    let (out, notes, _) = no_end_notes(&mut s);
    assert_eq!((out.stop, notes), (Stop::Done, 1));
    assert_eq!((out.text.as_str(), f.requests().len()), ("other model", 4));
}

#[test]
fn with_the_wait_off_a_half_answer_ends_the_turn_with_the_reason() {
    let f = fake();
    f.push(Ok(closed_early("half")));
    let (out, _, text) = no_end_notes(&mut session(&f, false, NetworkWaits::none()));
    assert_eq!((out.stop, text.as_str()), (Stop::Error, "half"));
    assert_eq!(out.text, "half");
    assert!(out.error.unwrap().starts_with("The answer was cut"));
}

#[test]
fn an_answer_that_keeps_getting_cut_ends_the_turn() {
    let f = fake();
    for _ in 0..3 {
        f.push(Ok(cut_after("x")));
    }
    let (out, _, text) = run(&mut session(&f, false, waits()));
    assert_eq!(out.stop, Stop::Error);
    assert!(out.error.unwrap().starts_with("The answer was cut"));
    assert_eq!((text.as_str(), f.requests().len()), ("xxx", 3));
}

#[test]
fn a_network_that_stays_away_ends_the_turn_with_the_reason() {
    let f = fake();
    f.push(Err(OFFLINE.into()));
    let short = NetworkWaits {
        delays: vec![Duration::from_millis(5)],
        first_answer: Duration::ZERO,
        ..waits()
    };
    let (out, notes, _) = run(&mut session(&f, false, short));
    assert_eq!((out.stop, notes), (Stop::Error, 0));
    assert_eq!(out.error.as_deref(), Some(OFFLINE));
}

#[test]
fn a_session_that_already_got_an_answer_waits_longer() {
    let f = fake();
    f.push(Ok(text_answer("one")));
    f.push(Err(OFFLINE.into()));
    f.push(Ok(text_answer("two")));
    let only_later = NetworkWaits {
        first_answer: Duration::ZERO,
        delays: vec![Duration::from_millis(1)],
        ..waits()
    };
    let mut s = session(&f, false, only_later);
    assert_eq!(run(&mut s).0.stop, Stop::Done);
    let (out, notes, text) = run(&mut s);
    assert_eq!((out.stop, notes, text.as_str()), (Stop::Done, 1, "two"));
}

#[test]
fn a_server_on_this_mac_that_does_not_answer_is_not_waited_for() {
    let f = fake();
    f.push(Err("couldn't connect".into()));
    let (out, notes, _) = run(&mut session(&f, true, waits()));
    assert_eq!((out.stop, notes), (Stop::Error, 0));
    assert_eq!(f.requests().len(), 1);
}

#[test]
fn an_address_that_is_wrong_is_not_waited_for() {
    let f = fake();
    f.push(Err("plain http isn't allowed for this address".into()));
    let (out, notes, _) = run(&mut session(&f, false, waits()));
    assert_eq!((out.stop, notes), (Stop::Error, 0));
}

#[test]
fn stop_ends_the_wait_at_once() {
    let f = fake();
    f.push(Err(OFFLINE.into()));
    let long = NetworkWaits {
        delays: vec![Duration::from_secs(15)],
        ..waits()
    };
    let mut s = session(&f, false, long);
    let stop = cancel();
    let asked = stop.clone();
    let started = Instant::now();
    let out = s.run("go", &stop, &mut |e| {
        if matches!(e, Event::Note { .. }) {
            asked.store(true, Ordering::SeqCst);
        }
    });
    assert_eq!((out.stop, out.error), (Stop::Interrupted, None));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn the_setting_turns_the_wait_off() {
    let data = std::env::temp_dir().join(format!("nl-agent-net-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    assert_eq!(NetworkWaits::from_settings(None).cuts, 3);
    assert_eq!(NetworkWaits::from_settings(Some(&data)).cuts, 3);
    std::fs::write(
        data.join("settings.json"),
        r#"{"version":1,"values":{"continueAfterNetworkLoss":false}}"#,
    )
    .unwrap();
    let off = NetworkWaits::from_settings(Some(&data));
    let _ = std::fs::remove_dir_all(&data);
    let f = fake();
    f.push(Err(OFFLINE.into()));
    let (out, notes, _) = run(&mut session(&f, false, off));
    assert_eq!((out.stop, notes, f.requests().len()), (Stop::Error, 0, 1));
}

#[test]
fn stop_after_a_cut_leaves_no_order_to_continue_behind() {
    let f = fake();
    f.push(Ok(cut_after("half ")));
    f.push(Ok(text_answer("fine")));
    let long = NetworkWaits {
        delays: vec![Duration::from_secs(15)],
        ..waits()
    };
    let mut s = session(&f, false, long);
    let stop = cancel();
    let asked = stop.clone();
    let out = s.run("go", &stop, &mut |e| {
        if matches!(e, Event::Note { .. }) {
            asked.store(true, Ordering::SeqCst);
        }
    });
    assert_eq!(out.stop, Stop::Interrupted);
    let (out, _, _) = run(&mut s);
    assert_eq!(out.stop, Stop::Done);
    let sent = messages(&f, 1);
    let texts: Vec<&str> = sent.iter().filter_map(|m| m["content"].as_str()).collect();
    assert!(texts.contains(&"half "), "{texts:?}");
    assert!(
        !texts.iter().any(|t| t.contains("Continue exactly")),
        "{texts:?}"
    );
}

#[test]
fn a_network_that_never_returns_after_a_cut_leaves_no_order_to_continue_behind() {
    let f = fake();
    f.push(Ok(cut_after("half ")));
    f.push(Err(OFFLINE.into()));
    f.push(Ok(text_answer("fine")));
    let short = NetworkWaits {
        delays: vec![Duration::from_millis(60)],
        first_answer: Duration::from_millis(100),
        later: Duration::from_millis(100),
        ..waits()
    };
    let mut s = session(&f, false, short);
    assert_eq!(run(&mut s).0.stop, Stop::Error);
    assert_eq!(run(&mut s).0.stop, Stop::Done);
    let sent = messages(&f, 2);
    let texts: Vec<&str> = sent.iter().filter_map(|m| m["content"].as_str()).collect();
    assert!(
        !texts.iter().any(|t| t.contains("Continue exactly")),
        "{texts:?}"
    );
}
