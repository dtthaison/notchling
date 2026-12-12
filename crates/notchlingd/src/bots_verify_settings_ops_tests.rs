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

fn cluster(r: &Rig, members: &[(&str, bool)], marked: &[&str]) {
    use crate::bots_checks::tests::{FakeBundler, FakeFleet};
    use notchling_engine::bots::marks::{Mark, MarkKind};
    let store = r.ops.store.clone();
    let org = crate::bots_verify_repro::remote::project_organization(&store, PROJECT);
    for node in marked {
        let mark = Mark {
            node: (*node).into(),
            kind: MarkKind::Checks,
            at_once: 1,
        };
        store.set_mark(&org, &mark, true, 1).unwrap();
    }
    let dir = r.root.join("checks");
    let checks = crate::bots_checks::NodeChecks::new(
        store,
        FakeFleet::new(members),
        Arc::new(notchling_engine::bots::outputs::OutputStore::new(&dir)),
        Arc::new(FakeBundler),
        dir.join("bundles"),
        Arc::new(|| 1_000),
    );
    r.ops.ops.bind_checks(Arc::new(checks));
}

fn reason(result: Result<Value, ApiError>) -> (notchling_local_api::ErrorCode, String) {
    let error = result.expect_err("refused");
    let reason = error
        .data
        .as_ref()
        .and_then(|data| data["reason"].as_str())
        .unwrap_or_default()
        .to_string();
    (error.code, reason)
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
    cluster(&r, &[("m1", true)], &["m1"]);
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
fn a_machine_outside_the_organization_or_without_a_checks_mark_is_refused() {
    use notchling_local_api::ErrorCode;
    let r = rig("settings-machine");
    cluster(&r, &[("m1", true), ("m2", true)], &["m1"]);
    let g = group(&r);
    assert_eq!(
        reason(request(&g, json!({"reproduceOn": "m9"}))),
        (ErrorCode::Forbidden, "machine_outside".to_string())
    );
    assert_eq!(
        reason(request(&g, json!({"reproduceOn": "m2"}))),
        (ErrorCode::Forbidden, "machine_unmarked".to_string())
    );
    assert!(open_cards(&r).is_empty());
    let settings = VerifySettings {
        reproduce_on: "m2".into(),
        ..VerifySettings::default()
    };
    assert_eq!(
        reason(g.call(
            &app_caller(),
            ops::BOTS_VERIFY_SETTINGS_APPLY,
            &json!({"project": PROJECT, "settings": settings}),
        )),
        (ErrorCode::Forbidden, "machine_unmarked".to_string())
    );
    assert_eq!(
        r.ops.store.verify_settings(PROJECT).expect("read"),
        VerifySettings::default()
    );
    request(&g, json!({"reproduceOn": "m1"})).expect("card for a marked machine");
    assert_eq!(open_cards(&r).len(), 1);
}

#[test]
fn without_a_cluster_any_machine_is_refused_and_mac_is_fine() {
    let r = rig("settings-nocluster");
    let g = group(&r);
    assert_eq!(
        reason(request(&g, json!({"reproduceOn": "m1"}))).1,
        "machine_outside"
    );
    request(&g, json!({"reproduceOn": "mac"})).expect("mac is always fine");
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

#[test]
fn a_card_opened_before_the_settings_changed_is_refused() {
    let r = rig("settings-stale-card");
    let g = group(&r);
    request(&g, json!({"post": "auto"})).expect("card");
    let cards = open_cards(&r);
    assert_eq!(cards.len(), 1);
    let apply = cards[0].change["apply"]["args"].clone();
    assert_eq!(apply["was"]["post"], json!(VerifySettings::default().post));
    let narrowed = request(&g, json!({"caps": {"comments": 1}})).expect("applied");
    assert_eq!(narrowed["applied"], true);
    let (_, why) = reason(g.call(&app_caller(), ops::BOTS_VERIFY_SETTINGS_APPLY, &apply));
    assert_eq!(why, "settings_changed");
    let saved = r.ops.store.verify_settings(PROJECT).expect("read");
    assert_eq!(saved.cap("comments"), 1);
    assert_ne!(saved.post, Post::Auto);
}
