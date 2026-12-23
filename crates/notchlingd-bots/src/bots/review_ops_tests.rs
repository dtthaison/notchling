use super::*;
use crate::bots_review::poll::tests::{
    pulls, rig as poll_rig, Rig as PollRig, DIFF, PULLS, SHA_A, WAIT,
};
use crate::consent_testkit::{agent_caller, app_caller};
use crate::setup_testkit::{cards, reason_of, Cards};
use crate::switches::SwitchFlag;
use notchling_engine::consent::State;
use std::sync::atomic::{AtomicI64, Ordering};

const PROJECT: &str = "p1";

struct Rig {
    poll: PollRig,
    c: Cards,
    group: Arc<ReviewOps>,
}

fn rig(tag: &str) -> Rig {
    let poll = poll_rig();
    let c = cards(tag);
    let switch = SwitchFlag::in_memory(crate::switches::BOTS, crate::switches::BOTS_OFF, true);
    let clock = Arc::new(AtomicI64::new(1_000_000));
    let bots = BotsOps::new(
        poll.store.clone(),
        c.consent.clone(),
        switch,
        Arc::new(move || clock.load(Ordering::SeqCst)),
    );
    bots.bind_dispatcher(&poll.dispatcher);
    let group = ReviewOps::new(bots);
    group.bind_heads(poll.heads.clone());
    Rig { poll, c, group }
}

impl Rig {
    fn agent(&self, op: &str, args: Value) -> Result<Value, ApiError> {
        self.group.call(&agent_caller(), op, &args)
    }

    fn open_cards(&self) -> Vec<notchling_engine::consent::Consent> {
        self.c
            .consent
            .store()
            .open_rows()
            .unwrap_or_default()
            .into_iter()
            .filter(|row| row.kind == BOT_CHANGE && row.state == State::Waiting)
            .collect()
    }
}

#[test]
fn each_op_has_its_tier() {
    let r = rig("review-tiers");
    assert_eq!(r.group.spec(ops::BOTS_REVIEW_RUN), Some(OpSpec::AGENT_ACTS));
    assert_eq!(
        r.group.spec(ops::BOTS_REVIEW_SETTINGS_GET),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        r.group.spec(ops::BOTS_REVIEW_SETTINGS_REQUEST),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(
        r.group.spec(ops::BOTS_REVIEW_SETTINGS_APPLY),
        Some(OpSpec::APP)
    );
    let refused = r.agent(
        ops::BOTS_REVIEW_SETTINGS_APPLY,
        json!({"project": PROJECT, "settings": ReviewSettings::default()}),
    );
    assert!(refused.is_err());
}

#[test]
fn review_run_reviews_one_pull_through_the_dispatcher() {
    let r = rig("review-run");
    r.poll.github.transport().ok(
        &format!("{PULLS}/7"),
        pulls(SHA_A).trim_start_matches('[').trim_end_matches(']'),
        None,
    );
    r.poll
        .github
        .transport()
        .ok(&format!("{PULLS}/7"), DIFF, None);
    let got = r
        .agent(ops::BOTS_REVIEW_RUN, json!({"project": PROJECT, "pull": 7}))
        .expect("started");
    assert_eq!(got["state"], "working");
    assert_eq!(got["post"], false);
    assert!(r.poll.dispatcher.wait_idle(WAIT));
    assert_eq!(r.poll.reviewer.calls(), vec![(7, SHA_A.to_string())]);
    assert_eq!(r.poll.store.runs_of_trigger("heads", 10).unwrap().len(), 1);
}

#[test]
fn review_run_is_refused_when_the_switch_is_off_or_the_project_is_unknown() {
    let r = rig("review-run-off");
    let unknown = r
        .agent(ops::BOTS_REVIEW_RUN, json!({"project": "nope", "pull": 7}))
        .expect_err("no project");
    assert_eq!(reason_of(&unknown), "no_project");
    assert!(r
        .agent(ops::BOTS_REVIEW_RUN, json!({"project": PROJECT}))
        .is_err());
    r.poll.switches.bots.set(false);
    let off = r
        .agent(ops::BOTS_REVIEW_RUN, json!({"project": PROJECT, "pull": 7}))
        .expect_err("off");
    assert_eq!(reason_of(&off), "switch_off");
    assert!(r.poll.reviewer.calls().is_empty());
}

#[test]
fn settings_read_the_defaults() {
    let r = rig("review-settings-get");
    let got = r
        .agent(ops::BOTS_REVIEW_SETTINGS_GET, json!({"project": PROJECT}))
        .expect("read");
    assert_eq!(got["everyMinutes"], 5);
    assert_eq!(got["post"], false);
    assert_eq!(got["rulesFile"], "AGENTS.md");
}

#[test]
fn a_narrower_change_applies_at_once_for_an_agent() {
    let r = rig("review-settings-narrow");
    let got = r
        .agent(
            ops::BOTS_REVIEW_SETTINGS_REQUEST,
            json!({"project": PROJECT, "everyMinutes": 30, "post": false}),
        )
        .expect("applied");
    assert_eq!(got["applied"], true);
    assert_eq!(
        r.poll.store.review_settings(PROJECT).unwrap().every_minutes,
        30
    );
    assert!(r.open_cards().is_empty());
}

#[test]
fn a_wider_change_from_an_agent_becomes_a_card_and_applies_only_from_the_app() {
    let r = rig("review-settings-wide");
    r.agent(
        ops::BOTS_REVIEW_SETTINGS_REQUEST,
        json!({"project": PROJECT, "post": true, "rulesFile": "docs/RULES.md"}),
    )
    .expect("card");
    let cards = r.open_cards();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].change["action"], "review_settings");
    let text = cards[0].facts[0]["args"]["text"]
        .as_str()
        .unwrap_or_default();
    assert_eq!(text, "post=on · rulesFile=docs/RULES.md");
    assert_eq!(
        r.poll.store.review_settings(PROJECT).unwrap(),
        ReviewSettings::default()
    );
    let apply = &cards[0].change["apply"];
    assert_eq!(apply["op"], ops::BOTS_REVIEW_SETTINGS_APPLY);
    r.group
        .call(
            &app_caller(),
            ops::BOTS_REVIEW_SETTINGS_APPLY,
            &apply["args"],
        )
        .expect("applied");
    let saved = r.poll.store.review_settings(PROJECT).unwrap();
    assert!(saved.post);
    assert_eq!(saved.rules_file, "docs/RULES.md");
}

#[test]
fn bad_settings_are_refused_before_any_card() {
    let r = rig("review-settings-bad");
    for args in [
        json!({"project": PROJECT, "everyMinutes": 1}),
        json!({"project": PROJECT, "everyMinutes": 61}),
        json!({"project": PROJECT, "rulesFile": "../etc/passwd"}),
        json!({"project": PROJECT, "post": "loud"}),
    ] {
        assert!(r.agent(ops::BOTS_REVIEW_SETTINGS_REQUEST, args).is_err());
    }
    assert!(r.open_cards().is_empty());
}

#[test]
fn the_card_line_lists_only_what_changes() {
    let before = ReviewSettings::default();
    let mut after = before.clone();
    after.every_minutes = 15;
    assert_eq!(difference(&before, &after), "everyMinutes=15");
}
