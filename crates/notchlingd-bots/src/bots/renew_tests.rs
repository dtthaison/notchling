use crate::bots_ops::tests::{rig, run_apply, Rig};
use notchling_engine::consent::BOT_CHANGE;
use notchling_local_api::ops;
use serde_json::json;

const NOW: i64 = 1_000_000;

fn verifier_expired(r: &Rig) {
    r.app(
        ops::BOTS_INSTALL,
        json!({"template": "maintainer", "project": "p", "only": ["verifier"]}),
    )
    .unwrap();
    let mut grant = r
        .store
        .live_grants("verifier", "p", NOW)
        .unwrap()
        .pop()
        .expect("grant");
    grant.expires_at = 1;
    r.store.upsert_grant(&grant).unwrap();
    assert!(r
        .store
        .live_grants("verifier", "p", NOW)
        .unwrap()
        .is_empty());
}

#[test]
fn renewing_asks_on_a_card_and_yes_gives_the_bot_a_live_grant_again() {
    let r = rig("renew-card", true);
    verifier_expired(&r);
    let opened = r
        .agent(
            ops::BOTS_RENEW_REQUEST,
            json!({"bot": "verifier", "project": "p"}),
        )
        .unwrap();
    let id = opened["request"]["id"].as_str().unwrap().to_string();
    let row = r.c.consent.get_row(&id).unwrap();
    assert_eq!(row.kind, BOT_CHANGE);
    assert_eq!(row.change["action"], "renew");
    assert_eq!(row.facts[0]["line"], "consent-bots-renew");
    assert!(r
        .store
        .live_grants("verifier", "p", NOW)
        .unwrap()
        .is_empty());
    run_apply(&r, &id, |_| {}).unwrap();
    assert_eq!(r.store.live_grants("verifier", "p", NOW).unwrap().len(), 1);
}

#[test]
fn the_app_can_ask_on_a_card_too_and_unknown_bots_are_refused() {
    let r = rig("renew-app", true);
    verifier_expired(&r);
    let opened = r
        .app(
            ops::BOTS_RENEW_REQUEST,
            json!({"bot": "verifier", "project": "p", "ask": true}),
        )
        .unwrap();
    assert!(opened["request"]["id"].is_string(), "{opened}");
    assert!(r
        .store
        .live_grants("verifier", "p", NOW)
        .unwrap()
        .is_empty());
    let e = r
        .agent(
            ops::BOTS_RENEW_REQUEST,
            json!({"bot": "scout", "project": "p"}),
        )
        .unwrap_err();
    assert_eq!(e.data.unwrap()["reason"], "bot_off");
    let e = r
        .agent(
            ops::BOTS_RENEW_REQUEST,
            json!({"bot": "nobody", "project": "p"}),
        )
        .unwrap_err();
    assert_eq!(e.data.unwrap()["reason"], "no_bot");
    let e = r
        .agent(
            ops::BOTS_RENEW_REQUEST,
            json!({"bot": "builder", "project": "p"}),
        )
        .unwrap_err();
    assert_eq!(e.data.unwrap()["reason"], "use_grant");
}
