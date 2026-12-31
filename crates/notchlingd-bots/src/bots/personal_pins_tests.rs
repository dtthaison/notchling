use std::path::Path;
use std::sync::{Arc, Mutex};

use notchling_local_api::ops;
use notchling_work::bots::personal::brain::{narrow, Choice};
use notchling_work::bots::personal::def::{Brain, BrainTool, BrainUse};
use serde_json::{json, Value};

use crate::bots_personal_brain::{DelegateBrain, Procs, Run};
use crate::bots_personal_ops::tests::{app, held, installed, root, Root};
use crate::bots_personal_ops::PersonalOps;
use crate::op_group::OpGroup;

pub(crate) type Calls = Arc<Mutex<Vec<(String, Option<String>)>>>;

pub(crate) fn after(args: &[String], flag: &str) -> Option<String> {
    let at = args.iter().position(|a| a == flag)?;
    args.get(at + 1).cloned()
}

fn command_line(answers: &[(&str, Value)]) -> (Run, Calls) {
    let calls: Calls = Arc::default();
    let seen = calls.clone();
    let answers: Vec<(String, String)> = answers
        .iter()
        .map(|(account, answer)| (account.to_string(), answer.to_string()))
        .collect();
    let run: Run = Arc::new(move |args: &[String], _: &(dyn Fn(u32) + Sync)| {
        let account = after(args, "--account").unwrap_or_default();
        let session = after(args, "--session");
        seen.lock().expect("calls").push((account.clone(), session));
        answers
            .iter()
            .find(|(name, _)| *name == account)
            .map(|(_, answer)| answer.clone())
            .ok_or_else(|| format!("no answer for {account}"))
    });
    (run, calls)
}

fn pinned(accounts: &[&str]) -> Brain {
    Brain {
        using: BrainUse::Override,
        role: "judge".into(),
        routine_role: "read".into(),
        tools: vec![BrainTool {
            name: "claude".into(),
            accounts: accounts.iter().map(|a| a.to_string()).collect(),
        }],
    }
}

pub(crate) fn wire(
    ops: &Arc<PersonalOps>,
    dir: &Path,
    accounts: &[&str],
    answers: &[(&str, Value)],
) -> Calls {
    let (run, calls) = command_line(answers);
    let prompts = dir.join("prompts");
    ops.bind_spawner(Arc::new(DelegateBrain::new(run, Procs::default(), prompts)));
    pin(ops, accounts);
    calls
}

pub(crate) fn pin(ops: &Arc<PersonalOps>, accounts: &[&str]) {
    let pool = [Choice {
        tool: "claude".into(),
        account: "auto".into(),
        model: "m".into(),
        effort: "high".into(),
        window: None,
    }];
    let picks = narrow(&pool, &pinned(accounts));
    ops.bind_pool(Arc::new(move |_: &str, _: i64| {
        Ok((picks.clone(), Vec::new()))
    }));
}

fn assistant(accounts: &[&str], answers: &[(&str, Value)]) -> (Root, Arc<PersonalOps>, Calls) {
    let r = root();
    let (spawn, _) = held();
    let ops = installed(&r.0, spawn);
    let calls = wire(&ops, &r.0, accounts, answers);
    (r, ops, calls)
}

pub(crate) fn say(ops: &Arc<PersonalOps>) -> Value {
    let args = json!({"bot": "assistant", "text": "x", "wait": true});
    ops.call(&app(), ops::BOTS_SAY, &args).expect("say")["turn"].clone()
}

pub(crate) fn refused(reason: &str) -> Value {
    json!({"error": {"exit": 4, "code": "forbidden", "reason": reason, "message": "No."}})
}

pub(crate) fn full_until(secs: f64) -> Value {
    let mut full = refused("limit_reached");
    full["error"]["resetsAt"] = json!(secs);
    full
}

pub(crate) fn answered(session: &str) -> Value {
    json!({"ok": true, "session": session, "reply": "Hi."})
}

pub(crate) fn asked(calls: &Calls) -> Vec<String> {
    let calls = calls.lock().expect("calls");
    calls.iter().map(|(account, _)| account.clone()).collect()
}

#[test]
fn a_refused_pin_hands_the_turn_to_the_next_one_and_its_session_goes_on() {
    let answers = [
        ("home", refused("limit_reached")),
        ("work", answered("s-work")),
    ];
    let (_r, ops, calls) = assistant(&["home", "work"], &answers);
    let first = say(&ops);
    assert_eq!(first["state"], "answered", "{first}");
    assert_eq!(first["reply"], "Hi.");
    assert_eq!(first["brain"], "claude:work");
    let second = say(&ops);
    assert_eq!(second["state"], "answered", "{second}");
    assert_eq!(second["note"], Value::Null, "{second}");
    let call = |account: &str, session: Option<&str>| (account.into(), session.map(String::from));
    assert_eq!(
        *calls.lock().expect("calls"),
        vec![
            call("home", None),
            call("work", None),
            call("home", None),
            call("work", Some("s-work")),
        ]
    );
}

#[test]
fn a_pin_that_is_off_signed_out_or_unknown_is_passed_over_too() {
    for reason in ["switch_off", "signed_out", "unknown_account"] {
        let answers = [("home", refused(reason)), ("work", answered("s-work"))];
        let (_r, ops, calls) = assistant(&["home", "work"], &answers);
        let turn = say(&ops);
        assert_eq!(turn["state"], "answered", "{reason}: {turn}");
        assert_eq!(turn["brain"], "claude:work", "{reason}");
        assert_eq!(asked(&calls), ["home", "work"], "{reason}");
    }
}

#[test]
fn a_run_that_started_is_never_given_to_the_next_pin() {
    let limit = json!({"ok": false, "error": "Claude: usage limit reached, resets in 2h"});
    let failed = json!({"exit": 1, "code": "failed", "reason": "failed", "message": "No."});
    let mut full_after = refused("limit_reached");
    full_after["result"] = limit.clone();
    let ran = [
        limit.clone(),
        json!({"error": failed, "result": limit}),
        full_after,
        json!({"ok": true, "reply": ""}),
    ];
    for answer in ran {
        let answers = [("home", answer.clone()), ("work", answered("s-work"))];
        let (_r, ops, calls) = assistant(&["home", "work"], &answers);
        let turn = say(&ops);
        assert_eq!(turn["brain"], "claude:home", "{answer}");
        assert_eq!(asked(&calls), ["home"], "{answer}");
    }
}

#[test]
fn a_turn_every_pin_refuses_waits_for_the_first_reset() {
    let answers = [
        ("off", refused("signed_out")),
        ("late", full_until(9_000.0)),
        ("soon", full_until(7_000.0)),
        ("full", refused("limit_reached")),
    ];
    let (_r, ops, calls) = assistant(&["off", "late", "soon", "full"], &answers);
    let turn = say(&ops);
    assert_eq!(turn["state"], "parked", "{turn}");
    assert_eq!(turn["reason"], "limit");
    assert_eq!(turn["resetAt"], 7_000_000);
    assert_eq!(turn["brain"], "claude:soon");
    assert_eq!(turn["signedOut"], json!(["off"]));
    assert_eq!(asked(&calls), ["off", "late", "soon", "full"]);
}

#[test]
fn a_parked_turn_names_the_signed_out_pins_in_short() {
    let (mail, id) = ("someone@example.com", "acct-0123456789abcdef");
    let answers = [
        (mail, refused("signed_out")),
        (id, refused("signed_out")),
        ("off", refused("switch_off")),
        ("work", full_until(7_000.0)),
    ];
    let (_r, ops, _) = assistant(&[mail, id, "off", "work"], &answers);
    let turn = say(&ops);
    assert_eq!(turn["state"], "parked", "{turn}");
    assert_eq!(turn["reason"], "limit");
    assert_eq!(
        turn["signedOut"],
        json!(["s***@e***.com", "acct-01234567…"])
    );
    let text = turn.to_string();
    assert!(!text.contains(mail) && !text.contains(id), "{text}");
}

#[test]
fn a_turn_whose_pins_are_all_signed_out_says_so() {
    let answers = [
        ("home", refused("signed_out")),
        ("work", refused("signed_out")),
    ];
    let (_r, ops, calls) = assistant(&["home", "work"], &answers);
    let turn = say(&ops);
    assert_eq!(turn["state"], "refused", "{turn}");
    assert_eq!(turn["reason"], "signed_out");
    assert_eq!(turn["signedOut"], Value::Null);
    assert_eq!(turn["brain"], "claude:home");
    assert_eq!(asked(&calls), ["home", "work"]);
}

#[test]
fn turns_that_ran_nothing_leave_the_days_turns_to_the_owner() {
    for refusal in [refused("limit_reached"), refused("signed_out")] {
        let answers = [("home", refusal.clone())];
        let (_r, ops, calls) = assistant(&["home"], &answers);
        for _ in 0..61 {
            say(&ops);
        }
        assert_eq!(asked(&calls).len(), 61, "{refusal}");
    }
}
