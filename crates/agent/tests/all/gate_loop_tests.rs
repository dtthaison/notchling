#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::catalog::ToolsMode;
use notchling_agent::run::{Config, Event, Outcome, Session, Stop};
use notchling_agent::secrets::Masker;
use notchling_agent::tools::Registry;
use notchling_engine::checks::turn_gate::{GateTool, TurnEnd, TurnGate, TurnVerdict};
use notchling_engine::providers::http_stream::ScriptedStream;
use serde_json::Value;
use std::sync::{Arc, Mutex};

struct Gate {
    verdicts: Mutex<Vec<TurnVerdict>>,
    asked: Mutex<Vec<TurnEnd>>,
}

impl Gate {
    fn new(verdicts: Vec<TurnVerdict>) -> Arc<Gate> {
        Arc::new(Gate {
            verdicts: Mutex::new(verdicts),
            asked: Mutex::new(Vec::new()),
        })
    }

    fn asked(&self) -> Vec<TurnEnd> {
        self.asked.lock().unwrap().clone()
    }
}

impl TurnGate for Gate {
    fn ended(&self, end: &TurnEnd) -> TurnVerdict {
        self.asked.lock().unwrap().push(end.clone());
        let mut verdicts = self.verdicts.lock().unwrap();
        if verdicts.is_empty() {
            TurnVerdict::Pass
        } else {
            verdicts.remove(0)
        }
    }
}

fn fail(attempt: u32, max: u32) -> TurnVerdict {
    TurnVerdict::Fail {
        feedback: "Checks failed: test failed: 1 failed".to_string(),
        attempt,
        max,
    }
}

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

fn run(f: &Arc<ScriptedStream>, gate: Arc<Gate>) -> (Outcome, Vec<String>) {
    let p: &'static notchling_agent::provider::openai::OpenAi = Box::leak(Box::new(keyless(f)));
    let registry: &'static Registry = Box::leak(Box::new(Registry::new()));
    let mut s = Session::new(
        p,
        registry,
        config(),
        std::env::temp_dir(),
        None,
        Masker::none(),
    )
    .with_id("agent-1")
    .with_turn_gate(gate);
    let mut seen = Vec::new();
    let out = s.run("fix it", &cancel(), &mut |e| {
        if let Event::Note { kind, .. } = e {
            seen.push(kind.to_string());
        }
    });
    (out, seen)
}

fn last_user(f: &Arc<ScriptedStream>, n: usize) -> String {
    let body: Value = serde_json::from_slice(f.requests()[n].body.as_ref().unwrap()).unwrap();
    let messages = body["messages"].as_array().unwrap();
    let user = messages.iter().rev().find(|m| m["role"] == "user").unwrap();
    user["content"].as_str().unwrap_or_default().to_string()
}

#[test]
fn a_failing_gate_runs_one_more_turn_with_the_feedback_then_ends_done() {
    let f = fake();
    f.push(Ok(text_answer("Done.")));
    f.push(Ok(text_answer("Fixed the test.")));
    let gate = Gate::new(vec![fail(1, 3), TurnVerdict::Pass]);
    let (out, seen) = run(&f, gate.clone());
    assert_eq!(out.stop, Stop::Done);
    assert_eq!(out.text, "Fixed the test.");
    assert_eq!(out.steps, 2);
    assert_eq!(seen, ["checks_gate"]);
    assert!(last_user(&f, 1).contains("Checks failed: test failed: 1 failed"));
    let asked = gate.asked();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].provider, GateTool::Notchling);
    assert_eq!(asked[0].session, "agent-1");
    assert!(!asked[0].retry);
    assert!(asked[1].retry);
}

#[test]
fn spent_retries_end_the_turn() {
    let f = fake();
    f.push(Ok(text_answer("Done.")));
    f.push(Ok(text_answer("Still done.")));
    f.push(Ok(text_answer("Never asked.")));
    let gate = Gate::new(vec![fail(1, 2), fail(2, 2), fail(3, 2)]);
    let (out, _) = run(&f, gate.clone());
    assert_eq!(out.stop, Stop::Done);
    assert_eq!(out.text, "Still done.");
    assert_eq!(out.steps, 2);
    assert_eq!(gate.asked().len(), 2);
}

#[test]
fn a_gate_that_never_counts_is_capped() {
    let f = fake();
    for _ in 0..8 {
        f.push(Ok(text_answer("Done.")));
    }
    let gate = Gate::new(vec![fail(1, 9); 8]);
    let (out, _) = run(&f, gate);
    assert_eq!(out.stop, Stop::Done);
    assert_eq!(
        out.steps,
        notchling_engine::checks::gate_limits::RETRIES_RANGE.1 + 1
    );
}

#[test]
fn without_a_gate_the_turn_ends_at_the_first_answer() {
    let f = fake();
    f.push(Ok(text_answer("Done.")));
    let p: &'static notchling_agent::provider::openai::OpenAi = Box::leak(Box::new(keyless(&f)));
    let registry = Registry::new();
    let mut s = Session::new(
        p,
        &registry,
        config(),
        std::env::temp_dir(),
        None,
        Masker::none(),
    );
    let out = s.run("fix it", &cancel(), &mut |_| {});
    assert_eq!(out.stop, Stop::Done);
    assert_eq!(out.steps, 1);
}
