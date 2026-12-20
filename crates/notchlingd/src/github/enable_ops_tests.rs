use super::*;
use crate::bots_verify::tests::{rig, rig_with, Rig, PROJECT};
use crate::consent_testkit::{agent_caller, app_caller};
use crate::github_app_ops::tests as app_tests;
use crate::op_group::OpGroup;
use notchling_engine::consent::State;
use notchling_engine::github::Repo;
use notchling_local_api::{Caller, OpSpec};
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
    r.ops
        .store
        .set_level(Some("verifier"), PROJECT, Level::Off)
        .unwrap();
    let (g, app) = bound(&r, false);
    let before = app.gh.calls.lock().unwrap().len();
    let got = enable(
        &g,
        json!({"repo": PROJECT, "bot": "verifier", "dryRun": true}),
    )
    .unwrap();
    assert_eq!(got["dryRun"], true);
    assert_eq!(got["reachChecked"], false);
    assert!(cards(&r).is_empty());
    assert_eq!(app.gh.calls.lock().unwrap().len(), before);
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

fn remap(r: &Rig, repo: &str, root: &str) {
    r.ops
        .store
        .set_project_repo(&notchling_engine::bots::review_state::ProjectRepo {
            project: PROJECT.into(),
            repo: repo.into(),
            root: root.into(),
            trusted: vec![],
        })
        .unwrap();
}

#[test]
fn a_card_whose_project_was_remapped_to_another_repository_is_refused() {
    let r = rig("enable-remap-repo");
    let (g, _app) = bound(&r, false);
    enable(&g, json!({"repo": PROJECT, "bot": "verifier", "off": true})).unwrap();
    let args = cards(&r)[0].change["apply"]["args"].clone();
    assert_eq!(args["repo"], PROJECT);
    assert!(args["root"].is_string() && args["organization"].is_string());
    let root = r.ops.store.project_repo(PROJECT).unwrap().unwrap().root;
    remap(&r, "octo/other", &root);
    let e = g
        .call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &args)
        .unwrap_err();
    assert_eq!(
        e.data.as_ref().and_then(|d| d["reason"].as_str()),
        Some("settings_changed")
    );
    assert_eq!(level(&r, "verifier"), Some(Level::Active));
}

#[test]
fn a_card_whose_project_folder_moved_is_refused() {
    let r = rig("enable-remap-root");
    let (g, _app) = bound(&r, false);
    enable(&g, json!({"repo": PROJECT, "bot": "verifier", "off": true})).unwrap();
    let args = cards(&r)[0].change["apply"]["args"].clone();
    remap(&r, PROJECT, "/somewhere/else");
    let e = g
        .call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &args)
        .unwrap_err();
    assert_eq!(
        e.data.as_ref().and_then(|d| d["reason"].as_str()),
        Some("settings_changed")
    );
    assert_eq!(level(&r, "verifier"), Some(Level::Active));
}

#[test]
fn a_card_for_another_app_than_the_one_now_linked_is_refused() {
    let r = rig("enable-app-changed");
    let (g, _app) = bound(&r, false);
    enable(&g, json!({"repo": PROJECT, "bot": "verifier", "off": true})).unwrap();
    let mut args = cards(&r)[0].change["apply"]["args"].clone();
    args["appId"] = json!("999");
    let e = g
        .call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &args)
        .unwrap_err();
    assert_eq!(
        e.data.as_ref().and_then(|d| d["reason"].as_str()),
        Some("settings_changed")
    );
}

#[test]
fn bots_in_another_organization_than_the_folder_are_refused() {
    let r = rig("enable-org-mismatch");
    r.ops
        .app(
            ops::BOTS_INSTALL,
            json!({"template": "review-only", "project": "other", "organization": "org-a"}),
        )
        .unwrap();
    let root = r.ops.store.project_repo(PROJECT).unwrap().unwrap().root;
    r.ops
        .store
        .set_project_repo(&notchling_engine::bots::review_state::ProjectRepo {
            project: "other".into(),
            repo: "octo/other".into(),
            root,
            trusted: vec![],
        })
        .unwrap();
    let (g, _app) = bound(&r, false);
    assert_eq!(
        reason(enable(
            &g,
            json!({"repo": "octo/other", "bot": "reviewer", "off": true})
        )),
        "org_mismatch"
    );
    assert!(cards(&r).is_empty());
}

#[test]
fn a_yes_after_the_bots_switch_went_off_changes_nothing() {
    let r = rig("enable-switch-off");
    let (g, _app) = bound(&r, false);
    enable(&g, json!({"repo": PROJECT, "bot": "verifier", "off": true})).unwrap();
    let args = cards(&r)[0].change["apply"]["args"].clone();
    r.ops.switch.set(false);
    let e = g
        .call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &args)
        .unwrap_err();
    assert_eq!(
        e.data.as_ref().and_then(|d| d["reason"].as_str()),
        Some("switch_off")
    );
    assert_eq!(level(&r, "verifier"), Some(Level::Active));
}

#[test]
fn a_yes_for_a_repository_that_stopped_being_reachable_is_refused() {
    let r = rig("enable-unreach-later");
    r.ops
        .store
        .set_level(Some("verifier"), PROJECT, Level::Off)
        .unwrap();
    let (g, app) = bound(&r, false);
    enable(&g, json!({"repo": PROJECT, "bot": "verifier"})).unwrap();
    let args = cards(&r)[0].change["apply"]["args"].clone();
    app_tests::suspend(&app);
    let e = g
        .call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &args)
        .unwrap_err();
    assert_eq!(
        e.data.as_ref().and_then(|d| d["reason"].as_str()),
        Some("not_reachable")
    );
    assert_eq!(level(&r, "verifier"), Some(Level::Off));
}

fn open_enable(r: &Rig, g: &VerifyOps, args: Value) -> Value {
    enable(g, args).unwrap();
    cards(r)[0].change["apply"]["args"].clone()
}

fn refused_as(result: Result<Value, ApiError>, expected: &str) {
    assert_eq!(
        result
            .unwrap_err()
            .data
            .as_ref()
            .and_then(|d| d["reason"].as_str()),
        Some(expected)
    );
}

#[test]
fn a_remap_during_the_live_lookup_makes_the_yes_stale() {
    let r = rig("enable-remap-during");
    r.ops
        .store
        .set_level(Some("verifier"), PROJECT, Level::Off)
        .unwrap();
    let (g, app) = bound(&r, false);
    let args = open_enable(&r, &g, json!({"repo": PROJECT, "bot": "verifier"}));
    let store = r.ops.store.clone();
    *app.gh.hook.lock().unwrap() = Some(Arc::new(move || {
        let row = store.project_repo(PROJECT).unwrap().unwrap();
        store
            .set_project_repo(&notchling_engine::bots::review_state::ProjectRepo {
                repo: "octo/elsewhere".into(),
                ..row
            })
            .unwrap();
    }));
    refused_as(
        g.call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &args),
        "settings_changed",
    );
    assert_eq!(level(&r, "verifier"), Some(Level::Off));
}

#[test]
fn the_switch_turning_off_during_the_live_lookup_changes_nothing() {
    let r = rig("enable-switch-during");
    r.ops
        .store
        .set_level(Some("verifier"), PROJECT, Level::Off)
        .unwrap();
    let (g, app) = bound(&r, false);
    let args = open_enable(&r, &g, json!({"repo": PROJECT, "bot": "verifier"}));
    let switch = r.ops.switch.clone();
    *app.gh.hook.lock().unwrap() = Some(Arc::new(move || {
        switch.set(false);
    }));
    refused_as(
        g.call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &args),
        "switch_off",
    );
    assert_eq!(level(&r, "verifier"), Some(Level::Off));
}

#[test]
fn an_apply_waits_for_the_bots_writer_lock_and_then_sees_the_change() {
    let r = rig("enable-writer-lock");
    let (g, _app) = bound(&r, false);
    let args = open_enable(
        &r,
        &g,
        json!({"repo": PROJECT, "bot": "verifier", "off": true}),
    );
    let hold = r.ops.ops.hold();
    let worker = {
        let g = g.clone();
        std::thread::spawn(move || g.call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &args))
    };
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!worker.is_finished());
    r.ops
        .store
        .set_level(Some("verifier"), PROJECT, Level::Watch)
        .unwrap();
    drop(hold);
    refused_as(worker.join().unwrap(), "settings_changed");
    assert_eq!(level(&r, "verifier"), Some(Level::Watch));
}

#[test]
fn turning_a_bot_off_works_before_any_app_is_linked() {
    let r = rig("enable-no-linked-app");
    let app = app_tests::rig("enable-unlinked");
    let g = group(&r);
    g.bind_app(app.ops.clone());
    let args = open_enable(
        &r,
        &g,
        json!({"repo": PROJECT, "bot": "verifier", "off": true}),
    );
    assert!(args["appId"].is_null());
    let done = g
        .call(&app_caller(), ops::GITHUB_ENABLE_APPLY, &args)
        .unwrap();
    assert_eq!(done["applied"], true);
    assert_eq!(level(&r, "verifier"), Some(Level::Off));
}

#[test]
fn a_project_remapped_between_lookup_and_target_never_shows_the_wrong_repository() {
    let r = rig("enable-remap-between");
    let (g, _app) = bound(&r, false);
    let other = Repo::parse("octo/elsewhere").unwrap();
    refused_as(
        g.enable_card(
            &agent_caller(),
            &json!({}),
            PROJECT,
            &other,
            "verifier",
            false,
        ),
        "settings_changed",
    );
    assert!(cards(&r).is_empty());
}

#[test]
fn a_caller_with_no_organization_gets_nothing_back_from_enable() {
    let r = rig("enable-no-org");
    let (g, app) = bound(&r, false);
    app.ops.bind_scope(Arc::new(|_: &Caller| None));
    for args in [
        json!({"repo": PROJECT, "bot": "verifier"}),
        json!({"repo": PROJECT, "bot": "verifier", "off": true}),
        json!({"repo": PROJECT, "bot": "verifier", "dryRun": true}),
        json!({"repo": PROJECT, "bot": "verifier", "off": true, "dryRun": true}),
    ] {
        refused_as(enable(&g, args), "no_organization");
    }
    assert!(cards(&r).is_empty());
}

#[test]
fn a_settings_change_rechecks_the_switch_once_it_holds_the_writer_lock() {
    let r = rig("projects-set-switch");
    let ops = r.ops.ops.clone();
    let hold = ops.hold();
    let worker = {
        let ops = ops.clone();
        std::thread::spawn(move || {
            ops.call(
                &app_caller(),
                ops::PROJECTS_SET,
                &json!({"project": PROJECT, "level": "watch"}),
            )
        })
    };
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(!worker.is_finished());
    r.ops.switch.set(false);
    drop(hold);
    refused_as(worker.join().unwrap(), "switch_off");
    assert_eq!(level(&r, "verifier"), Some(Level::Active));
}
