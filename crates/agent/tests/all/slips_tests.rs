use crate::common;

use common::*;
use notchling_agent::catalog::ToolsMode;
use notchling_agent::run::{Config, Event, Outcome, Session, Stop, LENGTH_NOTE};
use notchling_agent::secrets::Masker;
use notchling_agent::tools::{echo::Echo, Registry};
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

fn config(window: u64) -> Config {
    Config {
        model: "qwen".into(),
        system: "system".into(),
        max_steps: 10,
        max_budget_tokens: None,
        tools: ToolsMode::Native,
        window,
        source: "oneshot".into(),
        context: String::new(),
    }
}

fn session(f: &Arc<ScriptedStream>, window: u64, cwd: &Path) -> Session<'static> {
    let provider: &'static _ = Box::leak(Box::new(keyed(f)));
    let registry: &'static _ = Box::leak(Box::new(Registry::new().with(Box::new(Echo))));
    let (config, cwd) = (config(window), cwd.into());
    Session::new(provider, registry, config, cwd, None, Masker::none())
}

fn run(session: &mut Session, text: &str) -> (Outcome, Vec<String>) {
    let mut notes = Vec::new();
    let out = session.run(text, &cancel(), &mut |event| {
        if let Event::Note { kind, .. } = event {
            notes.push(kind.to_string());
        }
    });
    (out, notes)
}

fn empty() -> ScriptedAnswer {
    answer(&[finish_chunk("stop"), usage_chunk(7, 0)])
}

fn refused(tokens: u64) -> ScriptedAnswer {
    let message = format!(
        "This model's maximum context length is {tokens} tokens. However, your messages resulted in 99999 tokens."
    );
    ScriptedAnswer::new(400, &json!({"error": {"message": message}}).to_string())
}

fn not_ollama() -> ScriptedAnswer {
    ScriptedAnswer::new(404, "")
}

fn sent(f: &ScriptedStream, at: usize) -> Vec<Value> {
    let body: Value = serde_json::from_slice(f.requests()[at].body.as_ref().unwrap()).unwrap();
    body["messages"].as_array().unwrap().clone()
}

fn last_text(f: &ScriptedStream, at: usize) -> String {
    let last = sent(f, at).pop().unwrap();
    last["content"].as_str().unwrap().to_string()
}

#[test]
fn an_empty_answer_is_asked_for_again() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    f.push(Ok(empty()));
    f.push(Ok(text_answer("The code is 42.")));
    let (out, _) = run(&mut session(&f, 32768, dir.path()), "go");
    assert_eq!((out.stop, out.error), (Stop::Done, None));
    assert_eq!(out.text, "The code is 42.");
    assert_eq!(out.usage.input, 17);
    assert_eq!(sent(&f, 1), sent(&f, 0));
}

#[test]
fn a_second_empty_answer_brings_a_word_that_is_not_kept() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    for reply in [empty(), empty(), text_answer("Done."), text_answer("Yes.")] {
        f.push(Ok(reply));
    }
    let mut session = session(&f, 32768, dir.path());
    let (out, _) = run(&mut session, "go");
    assert_eq!((out.stop, out.text.as_str()), (Stop::Done, "Done."));
    assert!(last_text(&f, 2).contains("Your last answer was empty"));
    run(&mut session, "sure?");
    let kept: Vec<Value> = sent(&f, 3).iter().map(|m| m["content"].clone()).collect();
    assert_eq!(kept[1..], [json!("go"), json!("Done."), json!("sure?")]);
}

#[test]
fn a_model_that_says_nothing_ends_the_turn_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    (0..3).for_each(|_| f.push(Ok(empty())));
    let (out, _) = run(&mut session(&f, 32768, dir.path()), "go");
    assert_eq!(out.stop, Stop::Error);
    let reason = out.error.unwrap();
    assert!(reason.contains("empty answer 3 times"), "{reason}");
    assert_eq!(f.requests().len(), 3);
}

#[test]
fn a_call_that_was_cut_goes_back_as_json_the_server_can_read() {
    let dir = tempfile::tempdir().unwrap();
    for (cut, kept) in [
        (r#"{"text": "hel"#, json!({"text": "hel"})),
        ("not json at all", json!({})),
        ("[1, 2]", json!({})),
    ] {
        let f = fake();
        f.push(Ok(tool_answer("c1", "Echo", cut)));
        f.push(Ok(text_answer("I will try again.")));
        let (out, _) = run(&mut session(&f, 32768, dir.path()), "go");
        assert_eq!(out.stop, Stop::Done, "{cut}");
        let calls = sent(&f, 1)[2]["tool_calls"].clone();
        let given = calls[0]["function"]["arguments"].as_str().unwrap();
        assert_eq!(serde_json::from_str::<Value>(given).unwrap(), kept, "{cut}");
    }
}

#[test]
fn a_conversation_longer_than_the_model_reads_is_shortened_and_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    for reply in [
        not_ollama(),
        text_answer("Old answer."),
        refused(8192),
        text_answer("What was said."),
        text_answer("Next answer."),
    ] {
        f.push(Ok(reply));
    }
    let mut session = session(&f, 131_072, dir.path());
    run(&mut session, &"history ".repeat(9000));
    let (out, notes) = run(&mut session, "next");
    assert_eq!((out.stop, out.error), (Stop::Done, None));
    assert_eq!((out.text.as_str(), out.steps), ("Next answer.", 1));
    assert_eq!(notes, [LENGTH_NOTE]);
    let summary = last_text(&f, 3);
    assert!(summary.contains("history") && summary.len() < 8192 * 4);
    assert!(sent(&f, 4)[1]["content"]
        .as_str()
        .unwrap()
        .contains("What was said."));
    assert_eq!(last_text(&f, 4), "next");
}

fn whole(f: &ScriptedStream, at: usize) -> usize {
    sent(f, at).iter().map(|m| m.to_string().len()).sum()
}

#[test]
fn a_long_result_of_this_turn_is_cut_and_stays_in_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    let long = format!("start {} end", "x".repeat(24_000));
    let call = json!({"text": long}).to_string();
    for reply in [
        tool_answer("c1", "Echo", &call),
        not_ollama(),
        refused(4096),
        text_answer("Read it."),
    ] {
        f.push(Ok(reply));
    }
    let (out, notes) = run(&mut session(&f, 131_072, dir.path()), "go");
    assert_eq!((out.stop, out.error), (Stop::Done, None));
    assert_eq!(notes, [LENGTH_NOTE]);
    let result = last_text(&f, 3);
    assert!(result.len() < 3000, "{}", result.len());
    assert!(result.contains("start xxx") && result.contains("xxx end"));
    let file = result.rsplit("full output in ").next().unwrap();
    let kept = std::fs::read_to_string(file.trim_end_matches(']')).unwrap();
    assert!(kept.contains(&long));
    let given = sent(&f, 3)[2]["tool_calls"][0]["function"]["arguments"].clone();
    let given: Value = serde_json::from_str(given.as_str().unwrap()).unwrap();
    assert!(given["text"].as_str().unwrap().starts_with("start xxx"));
    assert!(whole(&f, 3) < 4096 * 4, "{}", whole(&f, 3));
}

#[test]
fn earlier_parts_are_summarized_too_when_shorter_results_are_not_enough() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    let call = json!({"text": "x".repeat(12_000)}).to_string();
    for reply in [
        not_ollama(),
        text_answer("Old answer."),
        tool_answer("c1", "Echo", &call),
        tool_answer("c2", "Echo", &call),
        refused(8192),
        text_answer("What was said."),
        text_answer("Read it."),
    ] {
        f.push(Ok(reply));
    }
    let mut session = session(&f, 131_072, dir.path());
    run(&mut session, &"history ".repeat(5000));
    let (out, notes) = run(&mut session, "next");
    assert_eq!((out.stop, out.error), (Stop::Done, None));
    assert_eq!((out.text.as_str(), notes.len()), ("Read it.", 1));
    assert!(sent(&f, 6)[1].to_string().contains("What was said."));
    assert!(whole(&f, 6) < 8192 * 4, "{}", whole(&f, 6));
}

#[test]
fn a_summary_that_is_too_long_itself_is_asked_for_with_less() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    for reply in [
        not_ollama(),
        text_answer("Old answer."),
        refused(8192),
        refused(8192),
        refused(8192),
        text_answer("What was said."),
        text_answer("Next answer."),
    ] {
        f.push(Ok(reply));
    }
    let mut session = session(&f, 131_072, dir.path());
    run(&mut session, &"history ".repeat(9000));
    let (out, _) = run(&mut session, "next");
    assert_eq!((out.stop, out.text.as_str()), (Stop::Done, "Next answer."));
    let asked: Vec<usize> = (3..6).map(|at| last_text(&f, at).len()).collect();
    assert!(asked[1] * 3 / 2 < asked[0] && asked[2] * 3 / 2 < asked[1]);
}

#[test]
fn a_model_that_reads_more_gets_its_whole_window_back() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    for reply in [
        not_ollama(),
        text_answer("Old answer."),
        refused(8192),
        text_answer("What was said."),
        text_answer("Next answer."),
        text_answer("From the larger one."),
    ] {
        f.push(Ok(reply));
    }
    let mut session = session(&f, 131_072, dir.path());
    let mailbox = session.mailbox();
    run(&mut session, &"history ".repeat(9000));
    let (out, _) = run(&mut session, "next");
    assert_eq!(out.context.window, 8192);
    mailbox.set_models(vec!["qwen".into(), "qwen-large".into()]);
    mailbox.set_model("qwen-large").unwrap();
    let (out, _) = run(&mut session, "and now?");
    assert_eq!(out.context.window, 131_072);
}

#[test]
fn a_first_message_that_never_fits_is_told_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    f.push(Ok(not_ollama()));
    (0..4).for_each(|_| f.push(Ok(refused(8192))));
    let mut session = session(&f, 131_072, dir.path());
    let (out, notes) = run(&mut session, &"history ".repeat(9000));
    assert_eq!((out.stop, notes.len()), (Stop::Error, 0));
    let reason = out.error.unwrap();
    assert!(reason.contains("maximum context length"), "{reason}");
    assert!(reason.contains("send less at once"), "{reason}");
    assert_eq!(f.requests().len(), 2);
}

#[test]
fn a_conversation_that_never_fits_says_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    f.push(Ok(not_ollama()));
    f.push(Ok(text_answer("Old answer.")));
    (0..20).for_each(|_| f.push(Ok(refused(8192))));
    let mut session = session(&f, 131_072, dir.path());
    run(&mut session, &"history ".repeat(9000));
    let (out, _) = run(&mut session, "next");
    assert_eq!(out.stop, Stop::Error);
    let reason = out.error.unwrap();
    assert!(reason.contains("start a new session"), "{reason}");
    assert!(f.requests().len() <= 12, "{}", f.requests().len());
}

#[test]
fn stop_ends_the_turn_between_two_tries() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    for reply in [not_ollama(), text_answer("Old answer."), refused(8192)] {
        f.push(Ok(reply));
    }
    let mut session = session(&f, 131_072, dir.path());
    run(&mut session, &"history ".repeat(9000));
    let stop = cancel();
    let out = session.run("next", &stop, &mut |event| {
        if let Event::Note { .. } = event {
            stop.store(true, Ordering::SeqCst);
        }
    });
    assert_eq!((out.stop, out.error), (Stop::Interrupted, None));
    assert_eq!(f.requests().len(), 3);
}

#[test]
fn an_answer_that_was_all_thinking_or_was_held_back_is_not_asked_for_again() {
    let dir = tempfile::tempdir().unwrap();
    for (finish, said) in [
        ("length", "longest answer"),
        ("content_filter", "content rules"),
    ] {
        let f = fake();
        f.push(Ok(answer(&[finish_chunk(finish), usage_chunk(7, 900)])));
        let (out, _) = run(&mut session(&f, 32768, dir.path()), "go");
        assert_eq!(out.stop, Stop::Error, "{finish}");
        let reason = out.error.unwrap();
        assert!(reason.contains(said), "{reason}");
        assert_eq!(f.requests().len(), 1, "{finish}");
    }
}

#[test]
fn an_empty_answer_on_the_last_step_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let f = fake();
    f.push(Ok(tool_answer("c1", "Echo", r#"{"text": "hi"}"#)));
    f.push(Ok(empty()));
    let provider: &'static _ = Box::leak(Box::new(keyed(&f)));
    let registry: &'static _ = Box::leak(Box::new(Registry::new().with(Box::new(Echo))));
    let config = Config {
        max_steps: 2,
        ..config(32768)
    };
    let cwd = dir.path().into();
    let mut session = Session::new(provider, registry, config, cwd, None, Masker::none());
    let (out, _) = run(&mut session, "go");
    assert_eq!(out.stop, Stop::Error);
    let reason = out.error.unwrap();
    assert!(
        reason.starts_with("The model sent an empty answer."),
        "{reason}"
    );
}
