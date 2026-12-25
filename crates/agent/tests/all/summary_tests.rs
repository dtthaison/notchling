#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::catalog::ToolsMode;
use notchling_agent::provider::textform::only_a_call;
use notchling_agent::run::{Config, Event, Outcome, Session, Stop};
use notchling_agent::secrets::Masker;
use notchling_agent::tools::echo::Echo;
use notchling_agent::tools::Registry;
use notchling_agent::transcript::{self, Line, Meta, Writer};
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

const DSML: &str = "<｜DSML｜ calls>\n<｜DSML｜ invoke name=\"Read\">\n<｜DSML｜ parameter name=\"file_path\" string=\"true\">/w/p5.txt</｜DSML｜ parameter>\n</｜DSML｜ invoke>\n</｜DSML｜ calls>";
const REFUSED: &str = "Couldn't compact the conversation: the summary was empty or cut off.";
const HEAD: &str = "Summary of the earlier conversation:\n";
const OWN: &str = "The user's own messages from before this summary, word for word, oldest first:";

fn config() -> Config {
    Config {
        model: "q".into(),
        system: "System.".into(),
        max_steps: 10,
        max_budget_tokens: None,
        tools: ToolsMode::Auto,
        window: 4096,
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

fn long_answer(text: &str) -> ScriptedAnswer {
    answer(&[
        text_chunk(&text.repeat(4000 / text.len())),
        finish_chunk("stop"),
        usage_chunk(2500, 3),
    ])
}

fn body(f: &ScriptedStream, at: usize) -> Value {
    serde_json::from_slice(f.requests()[at].body.as_ref().unwrap()).unwrap()
}

fn content(body: &Value, at: usize) -> String {
    body["messages"][at]["content"]
        .as_str()
        .unwrap()
        .to_string()
}

fn kept(summary: &str, messages: &[&str]) -> String {
    let mut text = format!("{HEAD}{summary}\n\n{OWN}");
    for message in messages {
        text.push_str(&format!("\n<user_message>\n{message}\n</user_message>"));
    }
    text
}

fn run(session: &mut Session, prompt: &str) -> (Outcome, Vec<String>) {
    let mut notes = Vec::new();
    let out = session.run(prompt, &cancel(), &mut |event| {
        if let Event::Note {
            kind: "compaction",
            text,
        } = event
        {
            notes.push(text.to_string());
        }
    });
    (out, notes)
}

fn summaries(path: &Path) -> Vec<String> {
    let records = transcript::read(path).unwrap();
    records
        .into_iter()
        .filter_map(|record| match record.line {
            Line::Compaction { summary, .. } => Some(summary),
            _ => None,
        })
        .collect()
}

#[test]
fn a_summary_that_is_a_tool_call_is_asked_for_once_more_in_prose() {
    for first in [
        DSML.to_string(),
        format!("Let me read it first.\n\n{DSML}"),
        format!("```\n{DSML}\n```"),
        "```xml\n<tool_call>{\"name\":\"Read\",\"arguments\":{}}</tool_call>\n```".to_string(),
    ] {
        let f = fake();
        f.push(Ok(long_answer("old ")));
        f.push(Ok(text_answer(&first)));
        f.push(Ok(text_answer("The user wants a strict parser.")));
        f.push(Ok(text_answer("Next answer.")));
        let p = keyless(&f);
        let dir = tempfile::tempdir().unwrap();
        let writer = writer(dir.path());
        let path = writer.path().to_path_buf();
        let registry = Registry::new();
        let cwd = dir.path().into();
        let mut session = Session::new(&p, &registry, config(), cwd, Some(writer), Masker::none());
        run(&mut session, "Keep the parser strict.");
        let (out, notes) = run(&mut session, "Go on.");
        assert_eq!((out.stop, out.text.as_str()), (Stop::Done, "Next answer."));
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(out.usage.input, 30);
        assert_eq!(f.requests().len(), 4);
        assert!(!content(&body(&f, 1), 0).contains("no tools"));
        assert!(content(&body(&f, 2), 0).contains("There are no tools here"));
        assert!(body(&f, 2).get("tools").is_none());
        assert_eq!(summaries(&path), ["The user wants a strict parser."]);
        let next = body(&f, 3);
        assert_eq!(
            content(&next, 1),
            kept(
                "The user wants a strict parser.",
                &["Keep the parser strict."]
            )
        );
        assert!(!next.to_string().contains("DSML"));
    }
}

#[test]
fn a_model_that_only_writes_a_call_leaves_the_conversation_as_it_was() {
    let f = fake();
    f.push(Ok(long_answer("old ")));
    f.push(Ok(text_answer(DSML)));
    f.push(Ok(text_answer(DSML)));
    f.push(Ok(text_answer("Next answer.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let writer = writer(dir.path());
    let path = writer.path().to_path_buf();
    let registry = Registry::new();
    let cwd = dir.path().into();
    let mut session = Session::new(&p, &registry, config(), cwd, Some(writer), Masker::none());
    run(&mut session, "Keep the parser strict.");
    let (out, notes) = run(&mut session, "Go on.");
    assert_eq!((out.stop, out.text.as_str()), (Stop::Done, "Next answer."));
    assert_eq!(notes, [REFUSED]);
    assert_eq!(f.requests().len(), 4);
    assert!(summaries(&path).is_empty());
    let next = body(&f, 3);
    assert_eq!(next["messages"].as_array().unwrap().len(), 4);
    assert_eq!(content(&next, 1), "Keep the parser strict.");
    assert_eq!(content(&next, 3), "Go on.");
}

#[test]
fn a_summary_that_names_a_call_form_is_kept() {
    for summary in [
        "Make the parser accept `<function=NAME>` calls, so that a -> b holds.",
        "Make the parser accept <function=NAME> calls, so that a -> b holds.",
        "Markers look like this:\n```\n<｜DSML｜ calls>\n```",
    ] {
        assert!(!only_a_call(summary), "{summary}");
        let f = fake();
        f.push(Ok(long_answer("old ")));
        f.push(Ok(text_answer(summary)));
        f.push(Ok(text_answer("Next answer.")));
        let p = keyless(&f);
        let dir = tempfile::tempdir().unwrap();
        let writer = writer(dir.path());
        let path = writer.path().to_path_buf();
        let registry = Registry::new();
        let cwd = dir.path().into();
        let mut session = Session::new(&p, &registry, config(), cwd, Some(writer), Masker::none());
        run(&mut session, "Keep the parser strict.");
        let (out, notes) = run(&mut session, "Go on.");
        assert_eq!((out.stop, out.text.as_str()), (Stop::Done, "Next answer."));
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(summaries(&path), [summary]);
    }
}

#[test]
fn kept_messages_are_masked_like_the_transcript() {
    let secret = "planted-secret-0123456789";
    let f = fake();
    f.push(Ok(tool_answer("c1", "Echo", "{\"text\": \"x\"}")));
    f.push(Ok(long_answer("old ")));
    f.push(Ok(text_answer("Recap.")));
    f.push(Ok(text_answer("Next answer.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new().with(Box::new(Echo));
    let cwd = dir.path().into();
    let masker = Masker::of(&[secret]);
    let mut session = Session::new(&p, &registry, config(), cwd, None, masker);
    let mailbox = session.mailbox();
    let mut steered = false;
    let asked = format!("Log in with {secret} first.");
    session.run(&asked, &cancel(), &mut |_| {
        if !std::mem::replace(&mut steered, true) {
            mailbox.steer(&format!("Or with {secret} then."), "chat", None);
        }
    });
    run(&mut session, "Go on.");
    let next = body(&f, f.requests().len() - 1);
    let told = content(&next, 1);
    assert!(told.starts_with(&format!("{HEAD}Recap.")), "{told}");
    assert!(told.contains("Log in with "), "{told}");
    assert!(told.contains("Or with "), "{told}");
    assert!(!told.contains(secret), "{told}");
}

fn block_of(content: &str) -> &str {
    &content[content.find(OWN).unwrap() - 2..]
}

fn sized(head: &str, bytes: usize) -> String {
    format!("{head} {}", "p".repeat(bytes - head.len() - 1))
}

fn talk(prompts: &[&str]) -> Arc<ScriptedStream> {
    let f = fake();
    f.push(Ok(long_answer("one ")));
    for number in 1..prompts.len() {
        f.push(Ok(text_answer(&format!("Summary {number}."))));
        f.push(Ok(long_answer("more ")));
    }
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let cwd = dir.path().into();
    let mut session = Session::new(&p, &registry, config(), cwd, None, Masker::none());
    for prompt in prompts {
        assert_eq!(run(&mut session, prompt).0.stop, Stop::Done);
    }
    assert_eq!(f.requests().len(), prompts.len() * 2 - 1);
    f
}

#[test]
fn the_first_request_stays_however_much_comes_after_it() {
    let first = format!("{} END OF FIRST", sized("FIRST REQUEST", 3000));
    let asked = [
        first.as_str(),
        &sized("SECOND", 1500),
        &sized("THIRD", 1500),
        &sized("FOURTH", 1500),
        "Go on.",
    ];
    let f = talk(&asked);
    let told = content(&body(&f, 8), 1);
    let block = block_of(&told);
    assert!(block.len() <= 2048, "{}", block.len());
    let messages: Vec<&str> = block.split("<user_message>\n").skip(1).collect();
    assert!(messages[0].starts_with("FIRST REQUEST"), "{block}");
    assert!(messages[0].contains("END OF FIRST"), "{block}");
    assert!(messages[0].contains("bytes left out"), "{block}");
    assert!(messages[0].len() <= 1100, "{}", messages[0].len());
    assert!(messages.last().unwrap().starts_with("FOURTH"), "{block}");
}

#[test]
fn a_request_that_leaves_the_kept_words_is_shown_to_the_summarizer() {
    let request = sized("REQUEST: keep the parser strict.", 700);
    let asked = [
        "Start.",
        &request,
        &sized("PASTE ONE", 1500),
        &sized("PASTE TWO", 1500),
        "Go on.",
    ];
    let f = talk(&asked);
    let kept = |at: usize| content(&body(&f, at), 1).contains("REQUEST: keep");
    let gone = [4, 6, 8]
        .into_iter()
        .find(|at| kept(at - 2) && !kept(*at))
        .unwrap();
    let source = content(&body(&f, gone - 1), 1);
    assert!(source.contains("REQUEST: keep"), "{source}");
    assert!(!source.contains("Start."), "{source}");
}

fn recap_after(users: &[String]) -> String {
    let mut lines: Vec<Value> = users
        .iter()
        .enumerate()
        .map(|(at, text)| json!({"v": 1, "t": "user", "ts": 1, "id": format!("u{}", at + 1), "text": text, "source": "terminal"}))
        .collect();
    lines.push(json!({"v": 1, "t": "assistant", "ts": 2, "id": "a1-1", "turn": 1, "blocks": [{"type": "text", "text": "Okay"}]}));
    lines.push(json!({"v": 1, "t": "compaction", "ts": 3, "summary": "Recap", "upTo": "a1-1"}));
    lines.iter().map(|line| format!("{line}\n")).collect()
}

#[test]
fn the_tags_count_towards_the_kept_words_limit() {
    let lines = recap_after(&vec!["go on".to_string(); 100]);
    let f = fake();
    f.push(Ok(text_answer("Done.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let cwd = dir.path().into();
    let mut session = Session::new(&p, &registry, config(), cwd, None, Masker::none());
    session.resume(&transcript::parse_lines(&lines));
    run(&mut session, "Next.");
    let told = content(&body(&f, 0), 1);
    let block = block_of(&told);
    assert!(block.len() <= 2048, "{}", block.len());
    assert!(block.len() > 1900, "{}", block.len());
}

const THRESHOLD_BYTES: usize = 3150 * 4;

fn crowded() -> Config {
    Config {
        window: 6000,
        system: "s".repeat(10_000),
        ..config()
    }
}

fn bytes_sent(body: &Value) -> usize {
    let messages = body["messages"].as_array().unwrap();
    messages
        .iter()
        .map(|message| message["content"].as_str().unwrap().len())
        .sum()
}

#[test]
fn kept_words_never_take_the_conversation_past_the_summary_threshold() {
    let prompts = [sized("ONE", 1500), sized("TWO", 1500), sized("THREE", 1500)];
    let f = fake();
    f.push(Ok(text_answer("Okay.")));
    f.push(Ok(text_answer("Okay.")));
    f.push(Ok(answer(&[
        text_chunk(&"long ".repeat(1600)),
        finish_chunk("stop"),
        usage_chunk(4000, 3),
    ])));
    f.push(Ok(text_answer("Recap.")));
    f.push(Ok(text_answer("Done.")));
    f.push(Ok(text_answer("Again.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let cwd = dir.path().into();
    let mut session = Session::new(&p, &registry, crowded(), cwd, None, Masker::none());
    for prompt in &prompts {
        run(&mut session, prompt);
    }
    assert_eq!(run(&mut session, "Next.").0.text, "Done.");
    let after = body(&f, 4);
    assert!(
        bytes_sent(&after) < THRESHOLD_BYTES,
        "{}",
        bytes_sent(&after)
    );
    assert!(content(&after, 1).contains("ONE"));
    assert_eq!(run(&mut session, "More.").0.text, "Again.");
}

fn crowded_talk(reported: u64) -> Arc<ScriptedStream> {
    let said = |text: &str, tokens: u64| {
        answer(&[
            text_chunk(text),
            finish_chunk("stop"),
            usage_chunk(tokens, 3),
        ])
    };
    let prompts = [
        sized("ONE", 700),
        sized("TWO", 900),
        sized("THREE", 900),
        "Next.".to_string(),
        sized("MORE", 100),
    ];
    let f = fake();
    f.push(Ok(said("Okay.", 2675)));
    f.push(Ok(said("Okay.", 2901)));
    f.push(Ok(said(&"long ".repeat(1600), 3127)));
    f.push(Ok(said("Recap.", 2000)));
    f.push(Ok(said("Done.", reported)));
    f.push(Ok(said("Again.", reported)));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let cwd = dir.path().into();
    let mut session = Session::new(&p, &registry, crowded(), cwd, None, Masker::none());
    for prompt in &prompts[..4] {
        run(&mut session, prompt);
    }
    assert_eq!(run(&mut session, &prompts[4]).0.text, "Again.");
    f
}

#[test]
fn a_small_window_is_not_summarized_again_right_after_a_summary() {
    let measured = bytes_sent(&body(&crowded_talk(0), 4)) as u64 / 4;
    let f = crowded_talk(measured);
    assert_eq!(f.requests().len(), 6);
    assert!(content(&body(&f, 4), 1).contains("THREE"));
}

#[test]
fn a_kept_request_that_gets_cut_down_is_shown_to_the_summarizer() {
    let request = sized("REQUEST: keep the parser strict.", 6000);
    let kept = ["Start.".to_string(), request.clone(), sized("LOG", 8000)];
    let f = fake();
    f.push(Ok(answer(&[
        text_chunk(&"long ".repeat(16_000)),
        finish_chunk("stop"),
        usage_chunk(10, 3),
    ])));
    f.push(Ok(text_answer("Recap two.")));
    f.push(Ok(text_answer("Done.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let cwd = dir.path().into();
    let large = Config {
        window: 32_768,
        ..config()
    };
    let session = Session::new(&p, &registry, large, cwd, None, Masker::none());
    let mut session = session.with_isolated(true);
    session.resume(&transcript::parse_lines(&recap_after(&kept)));
    run(&mut session, &sized("NEW", 7000));
    assert_eq!(run(&mut session, "Go on.").0.text, "Done.");
    let block = content(&body(&f, 2), 1);
    assert!(block.contains("Recap two."), "{}", &block[..200]);
    assert!(block.contains("REQUEST: keep"), "{}", block.len());
    assert!(!block.contains(&request), "{}", block.len());
    let source = content(&body(&f, 1), 1);
    assert!(source.contains(&request), "{}", source.len());
    assert!(!source.contains("Start."));
}

#[test]
fn a_reopened_session_keeps_no_more_words_than_fit_under_the_threshold() {
    let users: Vec<String> = (1..6).map(|n| sized(&format!("ASKED {n}"), 1500)).collect();
    let f = fake();
    f.push(Ok(text_answer("Done.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let cwd = dir.path().into();
    let mut session = Session::new(&p, &registry, crowded(), cwd, None, Masker::none());
    session.resume(&transcript::parse_lines(&recap_after(&users)));
    let (out, _) = run(&mut session, "Next.");
    assert_eq!(out.text, "Done.");
    assert_eq!(f.requests().len(), 1);
    let sent = body(&f, 0);
    assert!(bytes_sent(&sent) < THRESHOLD_BYTES, "{}", bytes_sent(&sent));
    assert!(content(&sent, 1).contains("ASKED 1"));
}

fn full_echo(id: &str, text: &str) -> ScriptedAnswer {
    answer(&[
        call_chunk(
            0,
            Some(id),
            Some("Echo"),
            &json!({"text": text}).to_string(),
        ),
        finish_chunk("tool_calls"),
        usage_chunk(2500, 3),
    ])
}

#[test]
fn a_failed_summary_is_not_asked_for_again_in_that_turn_and_its_tokens_count() {
    let f = fake();
    f.push(Ok(long_answer("old ")));
    for _ in 0..2 {
        f.push(Ok(text_answer(DSML)));
        f.push(Ok(text_answer(DSML)));
        f.push(Ok(full_echo("c1", "a")));
        f.push(Ok(full_echo("c2", "b")));
        f.push(Ok(long_answer("more ")));
    }
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new().with(Box::new(Echo));
    let cwd = dir.path().into();
    let mut session = Session::new(&p, &registry, config(), cwd, None, Masker::none());
    run(&mut session, "Keep the parser strict.");
    for (turn, sent) in [("Go on.", 6), ("And on.", 11)] {
        let (out, notes) = run(&mut session, turn);
        assert_eq!(out.stop, Stop::Done, "{:?}", out.error);
        assert_eq!(notes, [REFUSED]);
        assert_eq!(f.requests().len(), sent);
        assert_eq!(out.usage.input, 10 + 10 + 2500 * 3);
    }
}

#[test]
fn a_session_that_no_longer_fits_says_so_when_no_summary_can_be_had() {
    let refused = || {
        let message = "This model's maximum context length is 2048 tokens. However, your messages resulted in 99999 tokens.";
        ScriptedAnswer::new(400, &json!({"error": {"message": message}}).to_string())
    };
    let f = fake();
    f.push(Ok(long_answer("old ")));
    for _ in 0..3 {
        f.push(Ok(text_answer(DSML)));
        f.push(Ok(text_answer(DSML)));
        f.push(Ok(refused()));
    }
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let cwd = dir.path().into();
    let mut session = Session::new(&p, &registry, config(), cwd, None, Masker::none());
    run(&mut session, "Keep the parser strict.");
    let (out, notes) = run(&mut session, "Go on.");
    assert_eq!(out.stop, Stop::Error);
    let reason = out.error.unwrap();
    assert!(reason.contains("maximum context length"), "{reason}");
    assert_eq!(notes, [REFUSED; 3]);
    assert_eq!(f.requests().len(), 10);
}

#[test]
fn five_summaries_keep_the_first_request_once_and_a_resume_rebuilds_them() {
    let asked = [
        "FIRST REQUEST: keep the parser strict.",
        "Request 2.",
        "Request 3.",
        "Request 4.",
        "Request 5.",
        "Request 6.",
    ];
    let f = fake();
    f.push(Ok(long_answer("one ")));
    for number in 1..=5 {
        f.push(Ok(text_answer(&format!("Summary {number}."))));
        f.push(Ok(match number {
            5 => answer(&[
                text_chunk("Done."),
                finish_chunk("stop"),
                usage_chunk(100, 1),
            ]),
            _ => long_answer("more "),
        }));
    }
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let writer = writer(dir.path());
    let path = writer.path().to_path_buf();
    let registry = Registry::new();
    let cwd = dir.path().to_path_buf();
    let mut session = Session::new(
        &p,
        &registry,
        config(),
        cwd.clone(),
        Some(writer),
        Masker::none(),
    );
    for prompt in asked {
        assert_eq!(run(&mut session, prompt).0.stop, Stop::Done);
    }
    assert_eq!(summaries(&path).len(), 5);
    assert!(content(&body(&f, 1), 1).contains("FIRST REQUEST"));
    for later in [3, 5, 7, 9] {
        let source = content(&body(&f, later), 1);
        assert!(!source.contains("FIRST REQUEST"), "{source}");
    }
    let last = body(&f, 10);
    let told = kept("Summary 5.", &asked[..5]);
    assert_eq!(content(&last, 1), told);
    assert_eq!(last.to_string().matches("FIRST REQUEST").count(), 1);
    assert_eq!(content(&last, 2), "Request 6.");

    f.push(Ok(text_answer("Again.")));
    let mut resumed = Session::new(&p, &registry, config(), cwd, None, Masker::none());
    resumed.resume(&transcript::read(&path).unwrap());
    run(&mut resumed, "Next.");
    let again = body(&f, 11);
    assert_eq!(content(&again, 1), told);
    assert_eq!(again.to_string().matches("FIRST REQUEST").count(), 1);
}

#[test]
fn kept_messages_are_shortened_when_the_model_takes_less_than_they_were_cut_for() {
    let lines: String = [
        json!({"v": 1, "t": "user", "ts": 1, "id": "u1", "text": "long ".repeat(2400), "source": "terminal"}),
        json!({"v": 1, "t": "assistant", "ts": 2, "id": "a1-1", "turn": 1, "blocks": [{"type": "text", "text": "Okay"}]}),
        json!({"v": 1, "t": "compaction", "ts": 3, "summary": "Recap", "upTo": "a1-1"}),
    ]
    .iter()
    .map(|line| format!("{line}\n"))
    .collect();
    let message = "This model's maximum context length is 2048 tokens. However, your messages resulted in 99999 tokens.";
    let f = fake();
    f.push(Ok(ScriptedAnswer::new(
        400,
        &json!({"error": {"message": message}}).to_string(),
    )));
    f.push(Ok(text_answer("Done.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let cwd = dir.path().into();
    let large = Config {
        window: 32_768,
        ..config()
    };
    let mut session = Session::new(&p, &registry, large, cwd, None, Masker::none());
    session.resume(&transcript::parse_lines(&lines));
    let (out, _) = run(&mut session, "Next.");
    assert_eq!((out.stop, out.text.as_str()), (Stop::Done, "Done."));
    let (first, second) = (content(&body(&f, 0), 1), content(&body(&f, 1), 1));
    assert!(first.len() > 8000, "{}", first.len());
    assert!(second.len() < 1500, "{}", second.len());
    assert!(second.starts_with(&kept("Recap", &[])), "{second}");
    assert!(second.contains("bytes left out"), "{second}");
}

#[test]
fn only_what_the_user_typed_is_kept_word_for_word() {
    let user = |id: &str, text: &str, source: &str| json!({"v": 1, "t": "user", "ts": 1, "id": id, "text": text, "source": source});
    let lines: String = [
        user("u1", "Typed first.", "terminal"),
        user("s1", "!ls", "terminal"),
        user("u1-network1", "The app asked to go on.", "network"),
        user("u1-gate1", "A check's feedback.", "checks"),
        user("q1", "Typed while it worked.", "chat"),
        json!({"v": 1, "t": "assistant", "ts": 2, "id": "a1-1", "turn": 1, "blocks": [{"type": "text", "text": "Okay"}]}),
        json!({"v": 1, "t": "compaction", "ts": 3, "summary": "Recap", "upTo": "a1-1"}),
    ]
    .iter()
    .map(|line| format!("{line}\n"))
    .collect();
    let f = fake();
    f.push(Ok(text_answer("Done.")));
    let p = keyless(&f);
    let dir = tempfile::tempdir().unwrap();
    let registry = Registry::new();
    let cwd = dir.path().into();
    let mut session = Session::new(&p, &registry, config(), cwd, None, Masker::none());
    session.resume(&transcript::parse_lines(&lines));
    run(&mut session, "Next.");
    assert_eq!(
        content(&body(&f, 0), 1),
        kept("Recap", &["Typed first.", "Typed while it worked."])
    );
}
