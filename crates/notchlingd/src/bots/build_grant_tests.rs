use crate::bots_ops::tests::{rig, run_apply, Rig};
use crate::consent_testkit::agent_caller;
use notchling_engine::bots::grants::{card_key, covers};
use notchling_engine::consent::BOT_CHANGE;
use notchling_local_api::{ops, ApiError, ErrorCode};
use serde_json::{json, Value};

fn builder(r: &Rig, project: &str) {
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "maintainer", "project": project, "only": ["builder"]}),
    )
    .unwrap();
}

fn request(r: &Rig, args: Value) -> Result<Value, ApiError> {
    r.agent(ops::BOTS_GRANT_REQUEST, args)
}

fn apply(r: &Rig, id: &str, op: &str, mutate: impl Fn(&mut Value)) -> Result<Value, ApiError> {
    assert_eq!(r.c.consent.get_row(id).unwrap().change["apply"]["op"], op);
    run_apply(r, id, mutate)
}

fn reason(e: ApiError) -> String {
    e.data.unwrap()["reason"].as_str().unwrap().to_string()
}

#[test]
fn an_agent_request_opens_a_grant_card_and_grants_nothing_itself() {
    let r = rig("grant-card", true);
    builder(&r, "p");
    let opened = request(&r, json!({"bot": "builder", "project": "p"})).unwrap();
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let row = r.c.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, BOT_CHANGE);
    assert_eq!(row.change["action"], "grant");
    assert_eq!(row.change["bot"], "builder");
    assert_eq!(row.change["powers"]["checks"], true);
    assert!(row.change["powers"]["publish"]
        .as_array()
        .unwrap()
        .contains(&json!("draft_pr")));
    assert_eq!(
        r.store.grant_powers("builder", "p", 1_000_000).unwrap(),
        None
    );
    let again = request(&r, json!({"bot": "builder", "project": "p"})).unwrap();
    assert_eq!(again["request"]["id"], json!(id));
}

#[test]
fn an_allowed_grant_card_writes_the_powers_with_the_card_id() {
    let r = rig("grant-apply", true);
    builder(&r, "p");
    let opened = request(&r, json!({"bot": "builder", "project": "p"})).unwrap();
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let done = apply(&r, &id, ops::BOTS_GRANT_REQUEST, |_| {}).unwrap();
    assert_eq!(done["ready"], true);
    let found = r
        .store
        .grant_powers("builder", "p", 1_000_001)
        .unwrap()
        .expect("powers");
    assert_eq!(found.card_id, id);
    assert!(covers(&found.powers));
}

#[test]
fn a_grant_card_applied_with_changed_powers_grants_nothing() {
    let r = rig("grant-changed", true);
    builder(&r, "p");
    let opened = request(&r, json!({"bot": "builder", "project": "p"})).unwrap();
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let e = apply(&r, &id, ops::BOTS_GRANT_REQUEST, |a| {
        a["powers"]["publish"] = json!(["push", "issue"]);
    })
    .unwrap_err();
    assert_eq!(e.code, ErrorCode::Forbidden);
    assert_eq!(
        r.store.grant_powers("builder", "p", 1_000_001).unwrap(),
        None
    );
}

#[test]
fn a_request_for_unknown_bots_projects_or_actions_is_refused() {
    let r = rig("grant-bad", true);
    builder(&r, "p");
    for args in [
        json!({"bot": "planner", "project": "p"}),
        json!({"bot": "builder", "project": "nope"}),
        json!({"bot": "builder", "project": "p", "powers": {"publish": ["merge"]}}),
        json!({"bot": "builder", "project": "p", "powers": {"checks": "yes"}}),
        json!({"bot": "builder"}),
    ] {
        let e = request(&r, args.clone()).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{args}");
    }
    r.switch.set(false);
    assert_eq!(
        request(&r, json!({"bot": "builder", "project": "p"}))
            .unwrap_err()
            .code,
        ErrorCode::Forbidden
    );
}

#[test]
fn the_dry_run_shows_the_card_and_opens_none() {
    let r = rig("grant-dry", true);
    builder(&r, "p");
    let out = request(
        &r,
        json!({"bot": "builder", "project": "p", "dryRun": true,
            "powers": {"publish": ["push", "draft_pr"], "checks": false}}),
    )
    .unwrap();
    assert_eq!(out["dryRun"], true);
    assert_eq!(out["change"]["powers"]["checks"], false);
    assert!(r
        .c
        .consent
        .earlier(&agent_caller(), BOT_CHANGE, &card_key("builder", "p", 0))
        .unwrap()
        .is_none());
}

#[test]
fn the_app_may_grant_directly() {
    let r = rig("grant-app", true);
    builder(&r, "p");
    let done = r
        .app(
            ops::BOTS_GRANT_REQUEST,
            json!({"bot": "builder", "project": "p",
                "powers": {"publish": ["push"], "checks": true}}),
        )
        .unwrap();
    assert_eq!(done["ready"], false);
    assert!(r
        .store
        .grant_powers("builder", "p", 1_000_001)
        .unwrap()
        .is_some());
}

#[test]
fn the_renewal_card_opens_two_days_before_the_end_once() {
    let r = rig("grant-renew", true);
    builder(&r, "p");
    r.app(
        ops::BOTS_GRANT_REQUEST,
        json!({"bot": "builder", "project": "p"}),
    )
    .unwrap();
    let found = r
        .store
        .grant_powers("builder", "p", 1_000_001)
        .unwrap()
        .unwrap();
    let day = 86_400_000;
    r.ops.renew_grant("builder", "p", found.expires_at);
    let key = card_key("builder", "p", found.expires_at);
    let none = |r: &Rig| {
        r.c.consent
            .earlier(&agent_caller(), BOT_CHANGE, &key)
            .unwrap()
            .is_none()
    };
    assert!(none(&r));
    r.clock.store(
        found.expires_at - 2 * day + 1,
        std::sync::atomic::Ordering::SeqCst,
    );
    r.ops.renew_grant("builder", "p", found.expires_at);
    r.ops.renew_grant("builder", "p", found.expires_at);
    assert!(!none(&r));
    r.clock
        .store(found.expires_at + 1, std::sync::atomic::Ordering::SeqCst);
    r.ops.renew_grant("builder", "p", found.expires_at);
    assert_eq!(
        r.store
            .grant_powers("builder", "p", found.expires_at + 1)
            .unwrap(),
        None
    );
}

#[test]
fn the_shortcut_is_off_until_the_app_or_a_card_turns_it_on() {
    let r = rig("shortcut", true);
    builder(&r, "p");
    let get = |r: &Rig| r.agent(ops::PROJECTS_GET, json!({"project": "p"})).unwrap();
    assert_eq!(get(&r)["planShortcut"], false);
    let opened = r
        .agent(
            ops::PROJECTS_SET,
            json!({"project": "p", "planShortcut": true}),
        )
        .unwrap();
    assert_eq!(get(&r)["planShortcut"], false);
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        r.c.consent.get_row(&id).unwrap().change["action"],
        "shortcut"
    );
    apply(&r, &id, ops::PROJECTS_SET, |_| {}).unwrap();
    assert_eq!(get(&r)["planShortcut"], true);
    r.app(
        ops::PROJECTS_SET,
        json!({"project": "p", "planShortcut": false}),
    )
    .unwrap();
    assert_eq!(get(&r)["planShortcut"], false);
    let e = r
        .app(
            ops::PROJECTS_SET,
            json!({"project": "none", "planShortcut": true}),
        )
        .unwrap_err();
    assert_eq!(reason(e), "no_project");
}

#[test]
fn the_grant_card_defaults_to_a_writer_the_builder_can_run() {
    let r = rig("grant-default-writer", true);
    builder(&r, "p");
    let opened = request(&r, json!({"bot": "builder", "project": "p"})).unwrap();
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let row = r.c.consent.get_row(&id).unwrap();
    assert_eq!(row.change["powers"]["writer"]["tool"], "claude");
    assert_eq!(row.change["powers"]["stepUp"]["tool"], "claude");
}

#[test]
fn a_grant_with_a_writer_or_step_up_the_builder_cannot_run_is_refused_with_a_reason() {
    let r = rig("grant-bad-writer", true);
    builder(&r, "p");
    let agy = json!({"tool": "agy", "model": "gemini-4-carbon", "effort": "high"});
    for powers in [json!({"writer": agy}), json!({"stepUp": agy})] {
        let args = json!({"bot": "builder", "project": "p", "powers": powers});
        let e = request(&r, args.clone()).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{args}");
        assert_eq!(
            e.message,
            notchling_locale::bots::build_grant_writer_claude_only()
        );
        assert_eq!(reason(e), "writer_tool");
        let e = r.app(ops::BOTS_GRANT_REQUEST, args).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest);
    }
    assert_eq!(
        r.store.grant_powers("builder", "p", 1_000_000).unwrap(),
        None
    );
}
