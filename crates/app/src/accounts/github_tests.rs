use super::github::{
    create, flow_of, forget, get, link, parse, picked_from, start_url, Pending, CHOICES,
};
use crate::inbox::consent_family::{family_apply, Family};
use notchling_engine::github::needs::{Feature, STARTING};
use notchling_local_api::ops;
use serde_json::json;

fn reply() -> serde_json::Value {
    json!({
        "org": "personal",
        "app": {"appId": "4242", "login": "notch[bot]", "owner": "octo",
                "installUrl": "https://github.com/apps/notch/installations/new",
                "permissionsUrl": "https://github.com/settings/apps/notch/permissions",
                "features": ["verifier", "reviewer"], "keyEntry": "github-personal-app-key"},
        "installations": [
            {"account": "octo", "allRepos": true, "suspended": false,
             "missing": [{"feature": "verifier", "permission": "issues", "access": "write",
                          "grantUrl": "https://github.com/settings/apps/notch/permissions"}]},
            {"account": "acme", "allRepos": false, "suspended": true, "missing": []}
        ],
        "pending": {"state": "failed", "reason": "conversion"}
    })
}

#[test]
fn a_reply_becomes_the_page_with_rows_and_missing_permissions() {
    let page = parse(&reply()).expect("page");
    let bot = page.bot.clone().expect("bot");
    assert_eq!(bot.title(), "notch[bot]");
    assert!(bot.subtitle().contains("octo"));
    assert_eq!(page.installs.len(), 2);
    assert!(page.installs[0].line().contains('1'));
    assert!(page.installs[0].gap_lines()[0].contains("issues"));
    assert!(page.installs[1].line().contains("Suspended"));
    assert_eq!(page.pending, Some(Pending::Failed("conversion".into())));
    assert!(!format!("{page:?}").contains("github-personal-app-key"));
}

#[test]
fn no_bot_parses_to_an_empty_page() {
    let page = parse(&json!({"org": "work", "app": null, "installations": [], "pending": null}))
        .expect("page");
    assert_eq!(page.org, "work");
    assert!(page.bot.is_none() && page.installs.is_empty() && page.pending.is_none());
}

#[test]
fn requests_name_the_ops_and_never_carry_a_key() {
    let made = create(
        "personal",
        " octo ",
        false,
        &[Feature::Verifier, Feature::Reviewer],
    );
    assert_eq!(made.op, ops::GITHUB_APP_CREATE);
    assert_eq!(made.args["owner"], "octo");
    assert_eq!(made.args["ownerKind"], "user");
    assert_eq!(made.args["features"], "verifier,reviewer");
    assert_eq!(get("work").args["org"], "work");
    let linked = link("personal", "42", "my-key");
    assert_eq!(linked.op, ops::GITHUB_APP_LINK);
    assert_eq!(linked.args["keyEntry"], "my-key");
    assert_eq!(forget("personal", false).args["keepKey"], false);
}

#[test]
fn only_a_loopback_start_url_opens() {
    assert!(
        start_url(&json!({"startUrl": "http://127.0.0.1:5000/github/app/start?state=a"})).is_some()
    );
    assert!(start_url(&json!({"startUrl": "https://evil.example/"})).is_none());
}

#[test]
fn features_default_to_the_starting_set() {
    assert_eq!(picked_from(None), STARTING.to_vec());
    assert_eq!(
        picked_from(Some("builder, nonsense")),
        vec![Feature::Builder]
    );
    assert_eq!(CHOICES.len(), 5);
}

#[test]
fn an_approved_github_card_opens_the_flow() {
    let view = json!({
        "kind": "github_app",
        "change": {"action": "create", "apply": {"op": ops::GITHUB_APP_FLOW,
                   "args": {"org": "personal", "action": "create", "features": "verifier"}}}
    });
    assert_eq!(Family::of(&view), Some(Family::Endpoint));
    let apply = family_apply(&view).expect("apply");
    let flow = flow_of(&apply).expect("flow");
    assert_eq!(flow.org, "personal");
    assert_eq!(flow.action, "create");
    assert_eq!(flow.features.as_deref(), Some("verifier"));
    let forget = json!({
        "kind": "github_app",
        "change": {"action": "forget", "apply": {"op": ops::GITHUB_APP_FORGET,
                   "args": {"org": "personal", "keepKey": true}}}
    });
    assert!(flow_of(&family_apply(&forget).expect("apply")).is_none());
}

#[test]
fn the_card_lines_say_what_each_request_does() {
    use crate::inbox::consent_family::fact_line;
    let made = fact_line(
        "consent-github-create",
        &json!({"org": "personal", "features": "verifier,reviewer"}),
    )
    .expect("line");
    assert!(made.contains("personal") && made.contains("verifier"));
    let gone = fact_line(
        "consent-github-forget",
        &json!({"org": "personal", "keepKey": false}),
    )
    .expect("line");
    assert!(gone.contains("Vault"));
    assert!(fact_line("consent-github-link", &json!({"org": "personal"})).is_some());
}
