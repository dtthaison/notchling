use super::setup_lessons_tests::{lesson, off, reason_of, save_off, say, FMT, WHY};
use super::setup_parts_review_tests::{FakeBuilder, Gate, Rig};
use super::setup_queue_tests::rig_of;
use super::ChecksAsks;
use crate::cited::Cited;
use crate::consent_testkit::{agent_caller, app_caller, consent_as, shell};
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_engine::consent::{spec, AnswerOn, Consent, CHECKS_APPROVE};
use notchling_events::MemorySink;
use notchling_local_api::{ops, ApiError, OpSpec};
use notchling_locale as t;
use notchling_work::checks::lessons::{Off, Offs};
use notchling_work::checks::upgrades::job;
use notchling_work::checks::upgrades::testkit::raise;
use serde_json::{json, Value};
use std::sync::Arc;

const SAYS: &str = "the team formats\nby hand";
const SAID: &str = "the team formats by hand";

fn rig(tag: &str) -> Rig {
    rig_of(tag, &FakeBuilder::new(0, Gate::open()), false)
}

fn ask_with(asks: &ChecksAsks, r: &Rig, id: &str, more: Value) -> Result<Value, ApiError> {
    let mut args = json!({"path": r.path(), "lesson": id});
    for (key, value) in more.as_object().unwrap() {
        args[key] = value.clone();
    }
    asks.call(&agent_caller(), ops::CHECKS_LESSONS_REQUEST_SET, &args)
}

fn ask(r: &Rig, id: &str, more: Value) -> Result<Value, ApiError> {
    ask_with(&r.asks, r, id, more)
}

fn ask_off(r: &Rig) -> Consent {
    let more = json!({"on": false, "consent": {"reason": SAYS}});
    card_of(r, &ask(r, FMT, more).expect("a card"))
}

pub(super) fn card_of(r: &Rig, reply: &Value) -> Consent {
    assert_eq!(reply["state"], "waiting", "{reply}");
    let id = reply["request"]["id"].as_str().unwrap();
    r.consent.get_row(id).unwrap()
}

fn allow_args(row: &Consent) -> Value {
    let mut args = row.change["apply"]["args"].clone();
    args["consentId"] = json!(row.id);
    args
}

pub(super) fn apply(r: &Rig, args: &Value) -> Result<Value, ApiError> {
    let op = ops::CHECKS_LESSONS_SET;
    assert!(Cited::claims(&*r.asks, op, args));
    Cited::apply(&*r.asks, &app_caller(), op, args, &|given| {
        r.checks.call(&app_caller(), op, given)
    })
}

fn saved(r: &Rig) -> Vec<Off> {
    Offs::new(&r.data).of(&r.path()).unwrap()
}

#[test]
fn the_card_shows_the_change_and_allow_saves_who_asked() {
    let r = rig("lessons-ask-off");
    let op = ops::CHECKS_LESSONS_REQUEST_SET;
    assert_eq!(r.asks.spec(op), Some(OpSpec::AGENT_ACTS));
    let row = ask_off(&r);
    let title = super::setup_parts::job_title(job(FMT).unwrap());
    let why = super::setup_parts::job_why(job(FMT).unwrap());
    let facts = json!([
        {"line": "consent-checks-lesson-off", "args": {"project": r.path(), "lesson": title}},
        {"line": "consent-checks-lesson-why", "args": {"why": why}},
    ]);
    assert_eq!(row.facts, facts);
    assert_eq!(row.reason.as_deref(), Some(SAID), "the agent's own words");
    assert_eq!(row.kind, CHECKS_APPROVE);
    let on_phone = spec(&row.kind).unwrap().answer_on;
    assert_eq!(on_phone, AnswerOn::Mac, "a phone can only deny");
    assert!(saved(&r).is_empty(), "a card changes nothing");
    let reply = apply(&r, &allow_args(&row)).expect("applied");
    assert_eq!(reply["lesson"]["state"], "off");
    let kept = saved(&r);
    assert_eq!((kept[0].reason.as_str(), kept[0].by_agent), (SAID, true));
    let shown = lesson(&r, FMT);
    assert_eq!(
        (&shown["reason"], &shown["byAgent"]),
        (&json!(SAID), &json!(true))
    );
    let text = crate::checks_lessons_cli::text_for(&json!({ "lesson": shown }));
    assert!(
        text.contains(&t::settings::checks_lessons_by_agent(SAID)),
        "{text}"
    );
    let refused =
        super::setup_parts_review_tests::Rig::request(&r, json!({"parts": [format!("job:{FMT}")]}));
    let said = refused.unwrap_err().message;
    assert!(
        said.contains(&t::settings::checks_lessons_by_agent(SAID)),
        "{said}"
    );
    assert!(!said.contains(&t::settings::checks_lessons_off_because(SAID)));
    assert!(apply(&r, &allow_args(&row)).is_err(), "a card works once");
}

#[test]
fn a_lesson_that_changed_since_the_card_was_shown_is_left_alone() {
    let r = rig("lessons-ask-stale");
    let row = ask_off(&r);
    off(&r, FMT);
    let refused = apply(&r, &allow_args(&row)).unwrap_err();
    assert_eq!(reason_of(&refused), Some("stale"));
    let changed = t::settings::checks_lessons_changed();
    assert!(refused.message.contains(changed), "{refused:?}");
    assert_eq!(
        (saved(&r)[0].reason.as_str(), saved(&r)[0].by_agent),
        (WHY, false)
    );
    say(&r, FMT, json!({"on": true})).expect("on");
    let row = ask_off(&r);
    let raised = raise(FMT, 2);
    let refused = apply(&r, &allow_args(&row)).unwrap_err();
    assert_eq!(reason_of(&refused), Some("stale"));
    assert!(saved(&r).is_empty());
    drop(raised);
    let row = ask_off(&r);
    std::fs::write(r.project.join("rustfmt.toml"), "max_width = 100\n").unwrap();
    let refused = apply(&r, &allow_args(&row)).unwrap_err();
    assert!(refused.message.contains("already have"), "{refused:?}");
    assert!(saved(&r).is_empty());
}

#[test]
fn a_card_allows_only_what_it_showed() {
    let r = rig("lessons-ask-other");
    let row = ask_off(&r);
    let mut other = allow_args(&row);
    other["reason"] = json!("something else");
    assert_eq!(
        reason_of(&apply(&r, &other).unwrap_err()),
        Some("needs_consent")
    );
    let mut other = allow_args(&row);
    other["lesson"] = json!("rust.clippy-deny");
    assert_eq!(
        reason_of(&apply(&r, &other).unwrap_err()),
        Some("needs_consent")
    );
    assert!(saved(&r).is_empty());
    apply(&r, &allow_args(&row)).expect("the card is still good");
}

#[test]
fn an_agent_asks_to_turn_one_on_again() {
    let r = rig("lessons-ask-on");
    let refused = ask(&r, FMT, json!({"on": true})).unwrap_err();
    assert_eq!(reason_of(&refused), Some("no_change"));
    off(&r, FMT);
    let refused = ask(&r, FMT, json!({"on": false, "reason": "again"})).unwrap_err();
    assert_eq!(
        reason_of(&refused),
        Some("no_change"),
        "the user's words stay"
    );
    let row = card_of(&r, &ask(&r, FMT, json!({"on": true})).expect("a card"));
    assert_eq!(row.facts[0]["line"], "consent-checks-lesson-on");
    assert_eq!(lesson(&r, FMT)["state"], "off");
    let reply = apply(&r, &allow_args(&row)).expect("applied");
    assert_eq!(reply["lesson"]["state"], "offered");
    assert!(saved(&r).is_empty());
    save_off(&r.data, &r.path(), "rust.long-gone");
    let gone = ask(&r, "rust.long-gone", json!({"on": true})).expect("a card");
    let gone = card_of(&r, &gone);
    assert_eq!(gone.facts.as_array().unwrap().len(), 1);
    apply(&r, &allow_args(&gone)).expect("applied");
    assert!(saved(&r).is_empty());
}

#[test]
fn what_cannot_be_done_is_refused_before_a_card() {
    let builder = FakeBuilder::new(0, Gate::closed());
    let r = rig_of("lessons-ask-busy", &builder, true);
    let why = |more: Value, id: &str| {
        let refused = ask(&r, id, more).unwrap_err();
        reason_of(&refused).unwrap_or_default().to_string()
    };
    assert_eq!(why(json!({"on": false}), FMT), "reason_required");
    let given = json!({"on": false, "reason": SAYS});
    assert_eq!(why(given.clone(), "rust.nothing"), "unknown_lesson");
    assert_eq!(why(given.clone(), "go.golangci"), "does_not_fit");
    r.checks
        .start_job(&r.path(), job(FMT).unwrap(), None)
        .expect("started");
    builder.gate.wait_entered(1);
    assert_eq!(why(given, FMT), "running");
    builder.gate.release();
    r.wait_builder();
    assert!(ask(&r, FMT, json!({"reason": "no on"})).is_err());
}

#[test]
fn a_dry_run_and_a_key_ask_nothing_twice() {
    let r = rig("lessons-ask-key");
    let more = json!({"on": false, "consent": {"reason": SAYS}, "dryRun": true});
    let dry = ask(&r, FMT, more).expect("a dry run");
    assert_eq!(
        (&dry["dryRun"], &dry["would"]),
        (&json!(true), &json!("ask"))
    );
    let keyed = |on: bool| {
        let consent = json!({"reason": SAYS, "key": "k1"});
        ask(&r, FMT, json!({"on": on, "consent": consent}))
    };
    let first = card_of(&r, &keyed(false).expect("a card"));
    apply(&r, &allow_args(&first)).expect("applied");
    let again = keyed(false).expect("the same card");
    assert_eq!(again["request"]["id"], first.id);
    assert_eq!(reason_of(&keyed(true).unwrap_err()), Some("key_reused"));
}

#[test]
fn the_app_changes_it_at_once_and_a_plain_shell_gets_a_card() {
    let r = rig("lessons-ask-who");
    let who = consent_as(
        r.room.clone(),
        InboxOps::new(r.data.join("inbox"), r.room.clone()),
        Arc::new(MemorySink::new()),
        Arc::new(|| 1_000_000),
        shell("Terminal"),
    );
    let asks = ChecksAsks::new(who.clone(), r.checks.clone());
    let more = json!({"on": false, "reason": SAYS});
    let reply = ask_with(&asks, &r, FMT, more).expect("a card");
    assert_eq!(reply["state"], "waiting");
    assert!(saved(&r).is_empty());
    who.close();
    let args = json!({"path": r.path(), "lesson": FMT, "on": false, "reason": WHY});
    let op = ops::CHECKS_LESSONS_REQUEST_SET;
    let reply = r.asks.call(&app_caller(), op, &args).expect("at once");
    assert_eq!(
        (&reply["free"], &reply["lesson"]["state"]),
        (&json!(true), &json!("off"))
    );
    assert!(!saved(&r)[0].by_agent, "the user's own words");
}
