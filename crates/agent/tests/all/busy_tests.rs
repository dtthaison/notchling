#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::ask_card::{Card, CardAsk, Cards as CardStore, Reply};
use notchling_agent::auto_reviewer::ChatReviewer;
use notchling_agent::catalog::ToolsMode;
use notchling_agent::permission::{Answer, Mode, Permissions, Prompter};
use notchling_agent::provider::openai::OpenAi;
use notchling_agent::provider::{
    BusyWaits, ChatRequest, Completion, Delta, Message, Provider, ProviderError, Role, ToolSpec,
};
use notchling_agent::run::{Config, Event, NetworkWaits, Session, Stop, BUSY_NOTE};
use notchling_agent::secrets::Masker;
use notchling_agent::tools::{Class, Registry, Tool, ToolContext, ToolOutput};
use notchling_agent::transcript::{Meta, Writer};
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn table() -> BusyWaits {
    BusyWaits {
        delays: vec![ms(1), ms(2), ms(3), ms(4), ms(5), ms(6)],
        shortest: ms(1),
        longest: ms(60),
        in_all: ms(5000),
        say_after: ms(5000),
    }
}

fn busy_saying(message: &str) -> ScriptedAnswer {
    ScriptedAnswer::new(429, &format!("{{\"error\":{{\"message\":\"{message}\"}}}}"))
}

fn busy() -> ScriptedAnswer {
    busy_saying("concurrency limit reached")
}

fn busy_for(seconds: &str) -> ScriptedAnswer {
    let mut answer = busy();
    answer.headers.push(("Retry-After".into(), seconds.into()));
    answer
}

fn request(patient: bool) -> ChatRequest {
    ChatRequest {
        model: "qwen".into(),
        messages: vec![Message::new(Role::User, "hi")],
        patient,
        ..Default::default()
    }
}

fn ask(p: &OpenAi, patient: bool) -> (Result<Completion, ProviderError>, Vec<Delta>) {
    let mut deltas = Vec::new();
    let result = p.complete(&request(patient), &cancel(), &mut |d| deltas.push(d));
    (result, deltas)
}

fn push(f: &Arc<ScriptedStream>, answer: &ScriptedAnswer, times: usize) {
    for _ in 0..times {
        f.push(Ok(answer.clone()));
    }
}

fn is_busy(result: Result<Completion, ProviderError>) {
    match result {
        Err(ProviderError::Status { code: 429, message }) => {
            assert!(
                message.starts_with("The endpoint is busy (429)"),
                "{message}"
            )
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_busy_endpoint_is_waited_for_through_the_whole_table() {
    let f = fake();
    push(&f, &busy(), 6);
    f.push(Ok(text_answer("in")));
    let p = keyless(&f).with_busy(table());
    assert_eq!(ask(&p, true).0.unwrap().text, "in");
    assert_eq!(f.requests().len(), 7);

    push(&f, &busy(), 7);
    is_busy(ask(&p, true).0);
    assert_eq!(f.requests().len(), 14);
}

#[test]
fn the_waits_are_about_a_minute_and_a_half() {
    let waits = BusyWaits::default();
    let seconds: Vec<u64> = waits.delays.iter().map(Duration::as_secs).collect();
    assert_eq!(seconds, [2, 5, 10, 15, 25, 30]);
    assert_eq!(waits.longest, Duration::from_secs(60));
    assert_eq!(waits.in_all, Duration::from_secs(120));
    assert_eq!(waits.say_after, Duration::from_secs(3));
}

#[test]
fn a_long_retry_after_is_cut_to_the_longest_wait_and_ends_at_the_total() {
    let f = fake();
    push(&f, &busy_for("3600"), 8);
    let p = keyless(&f).with_busy(BusyWaits {
        in_all: ms(130),
        ..table()
    });
    let started = Instant::now();
    is_busy(ask(&p, true).0);
    assert_eq!(f.requests().len(), 3);
    assert!(started.elapsed() >= ms(120));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_retry_after_of_nothing_still_waits_a_little() {
    let f = fake();
    push(&f, &busy_for("0"), 8);
    let p = keyless(&f).with_busy(BusyWaits {
        shortest: ms(10),
        in_all: ms(35),
        ..table()
    });
    is_busy(ask(&p, true).0);
    assert_eq!(f.requests().len(), 4);
}

#[test]
fn no_money_left_ends_at_once() {
    let gone = [
        r#"{"error":{"message":"You exceeded your current quota","code":"insufficient_quota"}}"#,
        r#"{"error":{"message":"Please check your plan and billing details"}}"#,
        r#"{"error":{"message":"Your credit balance is too low to access the API"}}"#,
        r#"{"error":"Insufficient credits. Add more to keep going."}"#,
        r#"{"message":"Account balance is not enough"}"#,
        r#"{"error":{"message":"Your project has exceeded its monthly spending cap."}}"#,
        r#"{"error":{"message":"You reached your spending limit."}}"#,
        r#"{"error":{"code":"insufficient_funds"}}"#,
        r#"{"message":"Please recharge your account."}"#,
    ];
    for body in gone {
        for patient in [true, false] {
            let f = fake();
            push(&f, &ScriptedAnswer::new(429, body), 8);
            let p = keyless(&f).with_busy(table());
            is_busy(ask(&p, patient).0);
            assert_eq!(f.requests().len(), 1, "{body}");
        }
    }
}

#[test]
fn a_rate_limit_that_clears_by_itself_is_waited_for_even_when_it_names_billing() {
    let clears = [
        "Rate limit reached on requests per min. Add a payment method at /account/billing.",
        "You exceeded your current quota, check your plan and billing details. Please retry in 50s.",
        "Too many requests, try again in 2s or buy credits.",
        "The load balancer is busy.",
        "Invalid credential cache, too many requests",
    ];
    for message in clears {
        let f = fake();
        f.push(Ok(busy_saying(message)));
        f.push(Ok(text_answer("in")));
        let p = keyless(&f).with_busy(table());
        assert_eq!(ask(&p, true).0.expect(message).text, "in");
    }
}

#[test]
fn money_words_beside_a_time_to_wait_are_a_rate_limit() {
    let mut told = busy_saying("Rate limit exceeded. Upgrade at /settings/billing");
    told.headers.push(("Retry-After".into(), "0".into()));
    let delay = ScriptedAnswer::new(
        429,
        r#"{"error":{"message":"Check your plan and billing details.","details":[{"retryDelay":"30s"}]}}"#,
    );
    for (which, answer) in [told, delay].into_iter().enumerate() {
        let f = fake();
        f.push(Ok(answer));
        f.push(Ok(text_answer("in")));
        let p = keyless(&f).with_busy(table());
        assert!(ask(&p, true).0.is_ok(), "answer {which}");
    }

    let f = fake();
    let mut gone = ScriptedAnswer::new(429, r#"{"error":{"code":"insufficient_quota"}}"#);
    gone.headers.push(("Retry-After".into(), "0".into()));
    push(&f, &gone, 8);
    is_busy(ask(&keyless(&f).with_busy(table()), true).0);
    assert_eq!(f.requests().len(), 1);
}

#[test]
fn waits_the_server_asks_for_leave_the_table_for_answers_without_one() {
    let f = fake();
    push(&f, &busy_for("0"), 6);
    f.push(Ok(busy()));
    f.push(Ok(text_answer("in")));
    let p = keyless(&f).with_busy(table());
    assert_eq!(ask(&p, true).0.expect("waited").text, "in");
}

#[test]
fn a_second_try_after_a_cut_stream_counts_the_wait_already_made() {
    let f = fake();
    push(&f, &busy(), 3);
    let mut cut = ScriptedAnswer::new(200, "data: {\"choices\":[{\"delta\":{\"content\":\"");
    cut.then_error = Some("reset".into());
    f.push(Ok(cut));
    push(&f, &busy(), 8);
    let p = keyless(&f).with_busy(BusyWaits {
        say_after: Duration::ZERO,
        ..table()
    });
    let (result, deltas) = ask(&p, true);
    is_busy(result);
    assert_eq!(f.requests().len(), 8);
    let said = deltas
        .iter()
        .filter(|d| matches!(d, Delta::Busy { say: true, .. }));
    assert_eq!(said.count(), 1);
}

#[test]
fn a_side_call_waits_no_longer_than_its_own_short_tries() {
    let long = BusyWaits {
        delays: vec![Duration::from_secs(600); 6],
        ..table()
    };
    let f = fake();
    let p = keyless(&f).with_retry(vec![ms(1), ms(2)]).with_busy(long);
    push(&f, &busy_for("30"), 3);
    let started = Instant::now();
    let (result, deltas) = ask(&p, false);
    is_busy(result);
    assert_eq!((f.requests().len(), deltas.len()), (1, 0));
    assert!(started.elapsed() < Duration::from_secs(5));

    let f = fake();
    let p = keyless(&f)
        .with_retry(vec![ms(1), ms(2)])
        .with_busy(table());
    push(&f, &busy(), 4);
    let (result, deltas) = ask(&p, false);
    is_busy(result);
    assert_eq!((f.requests().len(), deltas.len()), (3, 0));
    push(&f, &busy(), 1);
    assert!(p.models(&cancel()).is_err());
}

#[test]
fn a_server_error_keeps_its_own_tries_and_is_not_said() {
    let f = fake();
    push(&f, &ScriptedAnswer::new(500, "down"), 5);
    let p = keyless(&f).with_busy(BusyWaits {
        say_after: Duration::ZERO,
        ..table()
    });
    let (result, deltas) = ask(&p, true);
    assert!(matches!(
        result,
        Err(ProviderError::Status { code: 500, .. })
    ));
    assert_eq!((f.requests().len(), deltas.len()), (4, 0));
}

#[test]
fn a_wait_is_said_once_when_it_passes_the_limit() {
    let f = fake();
    push(&f, &busy(), 3);
    f.push(Ok(text_answer("in")));
    let p = keyless(&f).with_busy(BusyWaits {
        say_after: ms(2),
        ..table()
    });
    let (result, deltas) = ask(&p, true);
    assert!(result.is_ok());
    let waits: Vec<(Duration, bool)> = deltas
        .iter()
        .filter_map(|d| match d {
            Delta::Busy { wait, say, .. } => Some((*wait, *say)),
            _ => None,
        })
        .collect();
    assert_eq!(waits, [(ms(1), false), (ms(2), true), (ms(3), false)]);
}

#[test]
fn a_stop_ends_a_long_wait() {
    let f = fake();
    push(&f, &busy(), 2);
    let p = keyless(&f).with_busy(BusyWaits {
        delays: vec![Duration::from_secs(30)],
        in_all: Duration::from_secs(120),
        ..table()
    });
    let stop = cancel();
    let press = stop.clone();
    let pressed = std::thread::spawn(move || {
        std::thread::sleep(ms(50));
        press.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();
    let result = p.complete(&request(true), &stop, &mut |_| {});
    assert_eq!(result.unwrap_err(), ProviderError::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(1));
    pressed.join().unwrap();
}

fn meta(home: &std::path::Path) -> Meta {
    Meta {
        id: "busy".into(),
        cwd: home.display().to_string(),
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
    }
}

fn session(
    f: &Arc<ScriptedStream>,
    waits: BusyWaits,
    writer: Option<Writer>,
    window: u64,
) -> Session<'static> {
    let p: &'static OpenAi = Box::leak(Box::new(keyless(f).with_busy(waits)));
    let registry: &'static Registry = Box::leak(Box::new(Registry::new()));
    let config = Config {
        model: "qwen".into(),
        system: "system".into(),
        max_steps: 10,
        max_budget_tokens: None,
        tools: ToolsMode::Off,
        window,
        source: "oneshot".into(),
        context: String::new(),
    };
    Session::new(
        p,
        registry,
        config,
        std::env::temp_dir(),
        writer,
        Masker::none(),
    )
}

fn run(s: &mut Session, prompt: &str) -> (Stop, Option<String>, Vec<String>) {
    let mut notes = Vec::new();
    let out = s.run(prompt, &cancel(), &mut |e| {
        if let Event::Note { kind, text } = e {
            if kind == BUSY_NOTE {
                notes.push(text.to_string());
            }
        }
    });
    (out.stop, out.error, notes)
}

#[test]
fn a_turn_waits_for_a_busy_endpoint_and_says_so_in_the_terminal_and_the_transcript() {
    let f = fake();
    push(&f, &busy(), 5);
    f.push(Ok(text_answer("back")));
    let home = temp("busy-turn");
    let writer = Writer::create(&home, meta(&home), 1_796_380_800_000, Masker::none()).unwrap();
    let path = writer.path().to_path_buf();
    let waits = BusyWaits {
        say_after: ms(2),
        ..table()
    };
    let (stop, error, notes) = run(&mut session(&f, waits, Some(writer), 32768), "go");
    assert_eq!((stop, error), (Stop::Done, None));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("busy"), "{notes:?}");
    let written = std::fs::read_to_string(path).unwrap();
    lines_match_the_schema(&written);
    let kept: Vec<&str> = written
        .lines()
        .filter(|line| line.contains(&format!("\"kind\":\"{BUSY_NOTE}\"")))
        .collect();
    assert_eq!(kept.len(), 1, "{written}");
    assert!(kept[0].contains(&notes[0]), "{written}");
}

#[test]
fn a_short_wait_in_a_turn_is_not_said() {
    let f = fake();
    f.push(Ok(busy()));
    f.push(Ok(text_answer("back")));
    let (stop, _, notes) = run(&mut session(&f, table(), None, 32768), "go");
    assert_eq!((stop, notes.len()), (Stop::Done, 0));
}

#[test]
fn a_turn_on_a_busy_endpoint_ends_with_the_error_after_the_last_wait() {
    let f = fake();
    push(&f, &busy(), 7);
    let (stop, error, _) = run(&mut session(&f, table(), None, 32768), "go");
    assert_eq!(stop, Stop::Error);
    assert!(error.unwrap().starts_with("The endpoint is busy (429)"));
    assert_eq!(f.requests().len(), 7);
}

#[test]
fn a_summary_of_a_long_conversation_waits_like_the_turn() {
    let f = fake();
    let window = 4096;
    let mut s = session(
        &f,
        BusyWaits {
            say_after: Duration::ZERO,
            ..table()
        },
        None,
        window,
    );
    let long = "word ".repeat(2000);
    for _ in 0..3 {
        f.push(Ok(text_answer("noted")));
        assert_eq!(run(&mut s, "a short one").0, Stop::Done);
    }
    let before = f.requests().len();
    push(&f, &busy(), 5);
    f.push(Ok(text_answer("the summary")));
    f.push(Ok(text_answer("done")));
    let (stop, error, notes) = run(&mut s, &long);
    assert_eq!((stop, error), (Stop::Done, None));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(f.requests().len(), before + 7);
}

fn lines_match_the_schema(written: &str) {
    let schema = schema::load();
    for line in written.lines() {
        let value: Value = serde_json::from_str(line).unwrap();
        let checked = schema::check(&schema, &schema, &value, "line");
        assert_eq!(checked, Ok(()), "{line}");
    }
}

fn long_conversation(f: &Arc<ScriptedStream>) -> Session<'static> {
    let waits = BusyWaits {
        say_after: Duration::ZERO,
        ..table()
    };
    let mut s = session(f, waits, None, 4096);
    for _ in 0..3 {
        f.push(Ok(text_answer("noted")));
        assert_eq!(run(&mut s, "a short one").0, Stop::Done);
    }
    s
}

#[test]
fn a_summary_that_stayed_busy_leaves_the_turn_no_second_wait() {
    let f = fake();
    let mut s = long_conversation(&f);
    let before = f.requests().len();
    push(&f, &busy(), 8);
    f.push(Ok(text_answer("never asked for")));
    let (stop, error, notes) = run(&mut s, &"word ".repeat(2000));
    assert_eq!(stop, Stop::Error);
    assert!(error.unwrap().starts_with("The endpoint is busy (429)"));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(f.requests().len(), before + 8);
}

#[test]
fn an_answer_that_had_started_leaves_the_next_request_its_own_wait() {
    let f = fake();
    push(&f, &busy(), 6);
    let mut half = ScriptedAnswer::new(200, &format!("data: {}\n\n", text_chunk("half ")));
    half.then_error = Some("reset".into());
    f.push(Ok(half));
    f.push(Ok(busy()));
    f.push(Ok(text_answer("and the rest")));
    let p: &'static OpenAi = Box::leak(Box::new(keyed(&f).with_busy(table())));
    let registry: &'static Registry = Box::leak(Box::new(Registry::new()));
    let config = Config {
        model: "qwen".into(),
        system: "system".into(),
        max_steps: 10,
        max_budget_tokens: None,
        tools: ToolsMode::Off,
        window: 32768,
        source: "oneshot".into(),
        context: String::new(),
    };
    let cwd = std::env::temp_dir();
    let network = NetworkWaits {
        delays: vec![Duration::ZERO],
        first_answer: Duration::from_secs(20),
        later: Duration::from_secs(20),
        cuts: 2,
    };
    let mut s =
        Session::new(p, registry, config, cwd, None, Masker::none()).with_network_waits(network);
    let (stop, error, _) = run(&mut s, "go");
    assert_eq!((stop, error), (Stop::Done, None));
    assert_eq!(f.requests().len(), 9);
}

#[test]
fn the_next_turn_has_its_own_wait() {
    let f = fake();
    let mut s = session(&f, table(), None, 32768);
    push(&f, &busy(), 7);
    assert_eq!(run(&mut s, "go").0, Stop::Error);
    for _ in 0..2 {
        push(&f, &busy(), 6);
        f.push(Ok(text_answer("back")));
        assert_eq!(run(&mut s, "go on").0, Stop::Done);
    }
}

#[test]
fn each_step_of_a_turn_has_its_own_wait() {
    let f = fake();
    push(&f, &busy(), 6);
    f.push(Ok(tool_answer("c1", "Change", "{}")));
    push(&f, &busy(), 6);
    f.push(Ok(text_answer("done")));
    let mut s = changing(&f, Permissions::headless(Mode::Full), None);
    let (stop, error, _) = run(&mut s, "change it");
    assert_eq!((stop, error), (Stop::Done, None));
}

struct StopsAsking(Arc<AtomicBool>);

impl Prompter for StopsAsking {
    fn confirm(&self, _: &str, _: &str) -> Answer {
        self.0.store(true, Ordering::SeqCst);
        Answer::No
    }

    fn ask(&self, _: &str, _: &[String]) -> Option<String> {
        None
    }
}

impl CardStore for StopsAsking {
    fn open(&self, _: &Card) -> Result<String, String> {
        Ok("card".into())
    }

    fn wait(&self, _: &str, _: Duration, _: &AtomicBool) -> Result<Reply, String> {
        self.0.store(true, Ordering::SeqCst);
        Err("cancelled".into())
    }

    fn withdraw(&self, _: &str) {}
}

#[test]
fn a_stop_while_an_approval_waits_is_a_cancelled_call_not_a_denial() {
    for card in [false, true] {
        let f = fake();
        f.push(Ok(tool_answer("c1", "Change", "{}")));
        let stop = cancel();
        let asked = Arc::new(StopsAsking(stop.clone()));
        let permissions = match card {
            false => Permissions::new(Mode::Ask, Some(asked)),
            true => Permissions::headless(Mode::Ask).with_cards(CardAsk {
                cards: asked,
                limit: Duration::from_secs(5),
                cancel: stop.clone(),
            }),
        };
        let home = temp("busy-stop");
        let writer = Writer::create(&home, meta(&home), 1_796_380_800_000, Masker::none()).unwrap();
        let path = writer.path().to_path_buf();
        let out = changing(&f, permissions, Some(writer)).run("change it", &stop, &mut |_| {});
        assert_eq!(out.stop, Stop::Interrupted);
        assert_eq!(out.denied, 0, "card {card}: {:?}", out.denials);
        let written = std::fs::read_to_string(path).unwrap();
        lines_match_the_schema(&written);
        assert!(!written.contains("\"state\":\"deny\""), "{written}");
        assert!(written.contains("cancelled before this ran"), "{written}");
    }
}

struct Change;

impl Tool for Change {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "Change".into(),
            description: "d".into(),
            parameters: json!({"type": "object"}),
        }
    }

    fn read_only(&self) -> bool {
        false
    }

    fn class(&self) -> Class {
        Class::Mcp
    }

    fn run(&self, _: &Value, _: &ToolContext) -> ToolOutput {
        ToolOutput::ok("changed")
    }
}

#[derive(Default)]
struct Cards(AtomicUsize);

impl Prompter for Cards {
    fn confirm(&self, _: &str, _: &str) -> Answer {
        self.0.fetch_add(1, Ordering::SeqCst);
        Answer::No
    }

    fn ask(&self, _: &str, _: &[String]) -> Option<String> {
        None
    }
}

fn changing(
    f: &Arc<ScriptedStream>,
    permissions: Permissions,
    writer: Option<Writer>,
) -> Session<'static> {
    let p: &'static OpenAi = Box::leak(Box::new(keyless(f).with_busy(table())));
    let registry: &'static Registry = Box::leak(Box::new(Registry::new().with(Box::new(Change))));
    let config = Config {
        model: "qwen".into(),
        system: "system".into(),
        max_steps: 10,
        max_budget_tokens: None,
        tools: ToolsMode::Auto,
        window: 32768,
        source: "oneshot".into(),
        context: String::new(),
    };
    Session::new(
        p,
        registry,
        config,
        std::env::temp_dir(),
        writer,
        Masker::none(),
    )
    .with_permissions(permissions)
}

fn reviewed(
    f: &Arc<ScriptedStream>,
    judged: &Arc<ScriptedStream>,
    waits: BusyWaits,
    cards: Arc<Cards>,
    writer: Option<Writer>,
) -> Session<'static> {
    let p: &'static OpenAi = Box::leak(Box::new(keyless(f)));
    let registry: &'static Registry = Box::leak(Box::new(Registry::new().with(Box::new(Change))));
    let config = Config {
        model: "qwen".into(),
        system: "system".into(),
        max_steps: 10,
        max_budget_tokens: None,
        tools: ToolsMode::Auto,
        window: 32768,
        source: "oneshot".into(),
        context: String::new(),
    };
    let reviewer = ChatReviewer::new(Arc::new(keyless(judged).with_busy(waits)), "judge");
    let permissions = Permissions::new(Mode::Auto, Some(cards)).with_reviewer(Arc::new(reviewer));
    Session::new(
        p,
        registry,
        config,
        std::env::temp_dir(),
        writer,
        Masker::none(),
    )
    .with_permissions(permissions)
}

#[test]
fn a_reviewer_waiting_for_a_busy_endpoint_is_said_and_then_decides() {
    let f = fake();
    f.push(Ok(tool_answer("c1", "Change", "{}")));
    f.push(Ok(text_answer("done")));
    let judged = fake();
    push(&judged, &busy(), 5);
    judged.push(Ok(text_answer(r#"{"decision":"allow","reason":"fine"}"#)));
    let home = temp("busy-review");
    let writer = Writer::create(&home, meta(&home), 1_796_380_800_000, Masker::none()).unwrap();
    let path = writer.path().to_path_buf();
    let waits = BusyWaits {
        say_after: ms(2),
        ..table()
    };
    let cards = Arc::new(Cards::default());
    let mut s = reviewed(&f, &judged, waits, cards.clone(), Some(writer));
    let (stop, error, notes) = run(&mut s, "change it");
    assert_eq!((stop, error), (Stop::Done, None));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(judged.requests().len(), 6);
    assert_eq!(cards.0.load(Ordering::SeqCst), 0);
    let written = std::fs::read_to_string(path).unwrap();
    lines_match_the_schema(&written);
    assert_eq!(written.matches(&notes[0]).count(), 1, "{written}");
    assert!(written.contains("\"state\":\"allow\""), "{written}");
    assert!(!written.contains("\"state\":\"busy\""), "{written}");
}

#[test]
fn a_stop_ends_a_reviewers_wait_without_a_card() {
    let f = fake();
    f.push(Ok(tool_answer("c1", "Change", "{}")));
    let judged = fake();
    push(&judged, &busy(), 3);
    let waits = BusyWaits {
        delays: vec![Duration::from_secs(20)],
        in_all: Duration::from_secs(120),
        ..table()
    };
    let cards = Arc::new(Cards::default());
    let mut s = reviewed(&f, &judged, waits, cards.clone(), None);
    let stop = cancel();
    let press = stop.clone();
    let pressed = std::thread::spawn(move || {
        std::thread::sleep(ms(200));
        press.store(true, Ordering::SeqCst);
    });
    let mut results = Vec::new();
    let started = Instant::now();
    let out = s.run("change it", &stop, &mut |e| {
        if let Event::ToolResult { content, .. } = e {
            results.push(content.to_string());
        }
    });
    assert!(started.elapsed() < Duration::from_millis(1200));
    pressed.join().unwrap();
    assert_eq!(out.stop, Stop::Interrupted);
    assert_eq!(out.denied, 0, "{:?}", out.denials);
    assert_eq!(cards.0.load(Ordering::SeqCst), 0);
    assert!(results.iter().all(|r| r != "changed"), "{results:?}");
    assert_eq!(f.requests().len(), 1);
}
