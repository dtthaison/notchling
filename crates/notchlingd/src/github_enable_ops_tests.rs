use super::*;
use crate::bots_verify::tests::{rig, rig_with, Rig, PROJECT};
use crate::consent_testkit::{agent_caller, app_caller};
use crate::github_app_ops::tests as app_tests;
use crate::op_group::OpGroup;
use notchling_engine::consent::State;
use notchling_local_api::OpSpec;
use std::sync::Arc;

fn group(r: &Rig) -> Arc<VerifyOps> {
    VerifyOps::new(r.verifier.clone(), r.ops.ops.clone())
}

fn bound(r: &Rig, selected: bool) -> (Arc<VerifyOps>, app_tests::Rig) {
    let app = app_tests::rig("enable-app");
    if selected {
        app_tests::select(&app);
    }
    app_tests::linked(&app);
    let g = group(r);
    g.bind_app(app.ops.clone());
    (g, app)
}

fn enable(g: &VerifyOps, args: Value) -> Result<Value, ApiError> {
    g.call(&agent_caller(), ops::GITHUB_ENABLE, &args)
}

fn reason(result: Result<Value, ApiError>) -> String {
    result
        .expect_err("refused")
        .data
        .as_ref()
        .and_then(|data| data["reason"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn cards(r: &Rig) -> Vec<notchling_engine::consent::Consent> {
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

fn level(r: &Rig, bot: &str) -> Option<Level> {
    r.ops
        .store
        .list_instances(Some(PROJECT), None)
        .unwrap()
        .into_iter()
        .find(|i| i.bot == bot)
        .map(|i| i.level)
}

#[test]
fn the_card_op_acts_for_agents_and_the_apply_is_for_the_app() {
    let r = rig("enable-specs");
    let g = group(&r);
    assert_eq!(g.spec(ops::GITHUB_ENABLE), Some(OpSpec::AGENT_ACTS));
    assert_eq!(g.spec(ops::GITHUB_ENABLE_APPLY), Some(OpSpec::APP));
    let refused = g.call(
        &agent_caller(),
        ops::GITHUB_ENABLE_APPLY,
        &json!({"project": PROJECT, "bot": "verifier", "on": false, "was": "active"}),
    );
    assert!(refused.is_err());
    assert_eq!(level(&r, "verifier"), Some(Level::Active));
}

#[test]
fn bad_input_and_an_unmapped_repository_are_refused_before_any_card() {
    let r = rig("enable-bad");
    let (g, _app) = bound(&r, false);
    assert_eq!(
        reason(enable(&g, json!({"repo": "nope", "bot": "reviewer"}))),
        "bad_repo"
    );
    assert_eq!(
        reason(enable(&g, json!({"repo": PROJECT, "bot": "builder"}))),
        "bad_bot"
    );
    assert_eq!(
        reason(enable(&g, json!({"repo": "octo/else", "bot": "reviewer"}))),
        "no_project"
    );
    assert!(cards(&r).is_empty());
}

#[test]
fn a_bot_already_that_way_answers_at_once_without_a_card() {
    let r = rig("enable-nochange");
    let (g, _app) = bound(&r, false);
    let got = enable(&g, json!({"repo": PROJECT, "bot": "verifier"})).unwrap();
    assert_eq!(got["changed"], false);
    assert_eq!(got["free"], true);
    assert_eq!(got["on"], true);
    assert!(cards(&r).is_empty());
}

#[test]
fn off_opens_a_card_and_the_yes_turns_the_bot_off() {
    let r = rig("enable-off");
    let (g, _app) = bound(&r, false);
    enable(&g, json!({"repo": PROJECT, "bot": "verifier", "off": true})).unwrap();
    assert_eq!(level(&r, "verifier"), Some(Level::Active));
    let open = cards(&r);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].change["action"], "disable");
    let apply = open[0].change["apply"].clone();
    assert_eq!(apply["op"], ops::GITHUB_ENABLE_APPLY);
    let done = g
        .call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &apply["args"])
        .unwrap();
    assert_eq!(done["on"], false);
    assert_eq!(level(&r, "verifier"), Some(Level::Off));
    assert_eq!(level(&r, "reviewer"), Some(Level::Active));
}

#[test]
fn on_asks_after_the_app_reaches_the_repository_and_the_yes_restores_the_level() {
    let r = rig("enable-on");
    r.ops
        .store
        .set_level(Some("verifier"), PROJECT, Level::Off)
        .unwrap();
    let (g, _app) = bound(&r, false);
    enable(&g, json!({"repo": PROJECT, "bot": "verifier"})).unwrap();
    let open = cards(&r);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].change["action"], "enable");
    g.call(
        &app_caller(),
        ops::GITHUB_ENABLE_APPLY,
        &open[0].change["apply"]["args"],
    )
    .unwrap();
    assert_eq!(level(&r, "verifier"), Some(Level::Active));
}

#[test]
fn on_for_a_repository_the_app_cannot_reach_is_refused_with_no_card() {
    let r = rig("enable-unreachable");
    r.ops
        .store
        .set_level(Some("verifier"), PROJECT, Level::Off)
        .unwrap();
    let (g, _app) = bound(&r, true);
    assert_eq!(
        reason(enable(&g, json!({"repo": PROJECT, "bot": "verifier"}))),
        "not_reachable"
    );
    assert!(cards(&r).is_empty());
    assert_eq!(level(&r, "verifier"), Some(Level::Off));
}

#[test]
fn on_without_a_bound_app_is_refused() {
    let r = rig("enable-noapp");
    r.ops
        .store
        .set_level(Some("verifier"), PROJECT, Level::Off)
        .unwrap();
    let g = group(&r);
    assert_eq!(
        reason(enable(&g, json!({"repo": PROJECT, "bot": "verifier"}))),
        "no_app"
    );
}

#[test]
fn a_dry_run_opens_nothing() {
    let r = rig("enable-dry");
    let (g, _app) = bound(&r, false);
    let got = enable(
        &g,
        json!({"repo": PROJECT, "bot": "verifier", "off": true, "dryRun": true}),
    )
    .unwrap();
    assert_eq!(got["dryRun"], true);
    assert!(cards(&r).is_empty());
}

#[test]
fn a_card_opened_before_the_level_changed_is_refused() {
    let r = rig("enable-stale");
    let (g, _app) = bound(&r, false);
    enable(&g, json!({"repo": PROJECT, "bot": "verifier", "off": true})).unwrap();
    let apply = cards(&r)[0].change["apply"]["args"].clone();
    r.ops
        .store
        .set_level(Some("verifier"), PROJECT, Level::Watch)
        .unwrap();
    let e = g
        .call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &apply)
        .unwrap_err();
    assert_eq!(
        e.data.as_ref().and_then(|d| d["reason"].as_str()),
        Some("settings_changed")
    );
    assert_eq!(level(&r, "verifier"), Some(Level::Watch));
}

#[test]
fn a_bot_the_project_lacks_is_installed_alone_from_its_template() {
    let r = rig_with("enable-install", "review-only", false);
    assert_eq!(level(&r, "verifier"), None);
    let (g, _app) = bound(&r, false);
    enable(&g, json!({"repo": PROJECT, "bot": "verifier"})).unwrap();
    let open = cards(&r);
    assert_eq!(open[0].change["apply"]["args"]["template"], "maintainer");
    g.call(
        &app_caller(),
        ops::GITHUB_ENABLE_APPLY,
        &open[0].change["apply"]["args"],
    )
    .unwrap();
    assert!(level(&r, "verifier").is_some());
    assert_eq!(level(&r, "planner"), None);
}
