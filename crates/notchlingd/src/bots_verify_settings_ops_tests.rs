use super::*;
use crate::bots_verify::tests::{rig, Rig, PROJECT};
use crate::consent_testkit::{agent_caller, app_caller};
use crate::op_group::OpGroup;
use notchling_engine::consent::State;
use notchling_local_api::OpSpec;
use std::sync::Arc;

fn group(r: &Rig) -> Arc<VerifyOps> {
    VerifyOps::new(r.verifier.clone(), r.ops.ops.clone())
}

fn request(g: &VerifyOps, args: Value) -> Result<Value, ApiError> {
    g.call(&agent_caller(), ops::BOTS_VERIFY_SETTINGS_REQUEST, &args)
}

fn open_cards(r: &Rig) -> Vec<notchling_engine::consent::Consent> {
    r.ops
        .ops
        .consent
        .store()
        .open_rows()
        .unwrap_or_default()
        .into_iter()
        .filter(|row| row.kind == BOT_CHANGE && row.state == State::Waiting)
        .collect()
}

#[test]
fn the_request_acts_for_agents_and_the_apply_is_for_the_app() {
    let r = rig("settings-specs");
    let g = group(&r);
    assert_eq!(
        g.spec(ops::BOTS_VERIFY_SETTINGS_REQUEST),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(g.spec(ops::BOTS_VERIFY_SETTINGS_APPLY), Some(OpSpec::APP));
    let refused = g.call(
        &agent_caller(),
        ops::BOTS_VERIFY_SETTINGS_APPLY,
        &json!({"project": PROJECT, "settings": VerifySettings::default()}),
    );
    assert!(refused.is_err());
}

#[test]
fn a_narrower_change_applies_at_once_without_a_card() {
    let r = rig("settings-narrower");
    let g = group(&r);
    let got = request(&g, json!({"post": "off", "caps": {"comments": 5}})).expect("applied");
    assert_eq!(got["applied"], true);
    assert_eq!(got["post"], "off");
    let saved = r.ops.store.verify_settings(PROJECT).expect("read");
    assert_eq!(saved.post, Post::Off);
    assert_eq!(saved.cap("comments"), 5);
    assert!(open_cards(&r).is_empty());
}

#[test]
fn a_wider_change_opens_a_card_and_changes_nothing_until_the_app_applies_it() {
    let r = rig("settings-wider");
    let g = group(&r);
    request(
        &g,
        json!({"post": "auto", "reproduceOn": "m1", "trusted": ["alice"]}),
    )
    .expect("card");
    let cards = open_cards(&r);
    assert_eq!(cards.len(), 1);
    let card = &cards[0];
    assert_eq!(card.change["action"], "verify_settings");
    let text = card.facts[0]["args"]["text"].as_str().unwrap_or_default();
    assert!(text.contains("post=auto") && text.contains("reproduceOn=m1"));
    let saved = r.ops.store.verify_settings(PROJECT).expect("read");
    assert_eq!(saved, VerifySettings::default());
    let apply = &card.change["apply"];
    assert_eq!(apply["op"], ops::BOTS_VERIFY_SETTINGS_APPLY);
    g.call(
        &app_caller(),
        ops::BOTS_VERIFY_SETTINGS_APPLY,
        &apply["args"],
    )
    .expect("applied");
    let saved = r.ops.store.verify_settings(PROJECT).expect("read");
    assert_eq!(saved.post, Post::Auto);
    assert_eq!(saved.reproduce_on, "m1");
    assert_eq!(saved.trusted, vec!["alice".to_string()]);
}

#[test]
fn bad_settings_are_refused_before_any_card() {
    let r = rig("settings-bad");
    let g = group(&r);
    for args in [
        json!({"post": "loud"}),
        json!({"reproduceOn": "a b"}),
        json!({"caps": {"pies": 3}}),
        json!({"caps": {"comments": 100000}}),
        json!({"trusted": ["no spaces"]}),
    ] {
        assert!(request(&g, args).is_err());
    }
    assert!(open_cards(&r).is_empty());
}

#[test]
fn the_card_line_lists_only_what_changes() {
    let before = VerifySettings::default();
    let mut after = before.clone();
    after.auto_queue = true;
    after.caps.insert("labels".into(), 9);
    assert_eq!(
        difference(&before, &after),
        "autoQueue=true · caps.labels=9"
    );
}
