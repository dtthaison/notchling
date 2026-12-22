use super::*;
use notchling_engine::consent::SayGrant;
use notchling_events::kinds::choices::AgentTool;

fn app() -> Caller {
    Caller {
        tier: Tier::App,
        client: ClientKind::App,
        peer: None,
        pid: None,
    }
}

fn say(r: &Rig, id: &str) -> Value {
    r.call(ops::SESSION_SAY, json!({"id": id, "text": TEXT}))
        .expect("say")
}

fn answer(r: &Rig, id: &str, window: &str) -> Result<Value, ApiError> {
    r.consent.call(
        &app(),
        ops::CONSENT_ANSWER,
        &json!({"consentId": id, "decision": "allow", "for": window}),
    )
}

fn granted(r: &Rig) -> String {
    let card = r.card_of(&say(r, "other"));
    answer(r, &card, "8h").expect("allowed for a while");
    r.consent
        .wait_for(&card, Duration::from_secs(5))
        .expect("applied");
    card
}

fn sent(r: &Rig) -> usize {
    r.ops_run()
        .iter()
        .filter(|op| *op == ops::SESSION_SEND)
        .count()
}

fn as_session(r: &Rig, who: AgentIdentity) {
    *r.who.lock().unwrap() = who;
}

fn parent() -> AgentIdentity {
    let mut who = verified("parent");
    who.organization = Some("Personal".to_string());
    who
}

#[test]
fn a_timed_yes_skips_the_card_for_that_pair_only() {
    let r = rig("grant-pair");
    let grant = granted(&r);
    assert_eq!(sent(&r), 1);
    let again = say(&r, "other");
    assert_eq!(again["free"], json!(true), "{again}");
    assert_eq!(again["grant"]["id"], json!(grant));
    assert_eq!(sent(&r), 2);
    r.card_of(&say(&r, "grand"));
    for op in [ops::SESSION_HALT, ops::SESSION_DISCARD] {
        let reply = r
            .call(op, json!({"id": "other", "how": "stop"}))
            .expect("asks");
        r.card_of(&reply);
    }
    assert_eq!(sent(&r), 2);
}

#[test]
fn a_slash_command_still_asks() {
    let r = rig("grant-slash");
    granted(&r);
    let reply = r
        .call(
            ops::SESSION_SAY,
            json!({"id": "other", "text": "/compact", "asCommand": true}),
        )
        .expect("asks");
    r.card_of(&reply);
    assert_eq!(sent(&r), 1);
}

#[test]
fn another_sender_organization_or_an_unverified_one_still_asks() {
    let mut stranger = parent();
    stranger.session = Some("grand".to_string());
    let mut unknown = parent();
    unknown.organization = None;
    let mut unverified = parent();
    unverified.verified = false;
    let mut other_tool = parent();
    other_tool.tool = AgentTool::Codex;
    let variants = [stranger, unknown, unverified, other_tool];
    for (at, who) in variants.into_iter().enumerate() {
        let r = rig(&format!("grant-other-{at}"));
        granted(&r);
        as_session(&r, who.clone());
        let reply = say(&r, "other");
        assert_eq!(reply["state"], json!("waiting"), "{who:?} {reply}");
        assert_eq!(sent(&r), 1);
    }
    let r = rig("grant-abroad");
    granted(&r);
    let mut abroad = parent();
    abroad.organization = Some("Work".to_string());
    as_session(&r, abroad);
    let refused = r
        .call(ops::SESSION_SAY, json!({"id": "other", "text": TEXT}))
        .unwrap_err();
    assert_eq!(reason(&refused), "other_organization");
    assert_eq!(sent(&r), 1);
}

#[test]
fn an_expired_or_ended_grant_asks_again() {
    let r = rig("grant-ends");
    let grant = granted(&r);
    let ended = r
        .call(ops::SESSION_GRANTS_END, json!({"id": grant}))
        .expect("the sender ends it");
    assert_eq!(ended["ended"], json!(true));
    r.card_of(&say(&r, "other"));

    let r = rig("grant-expires");
    let old = SayGrant {
        id: "c-old".to_string(),
        tool: "claude".to_string(),
        sender: "parent".to_string(),
        receiver: "other".to_string(),
        receiver_name: "name of other".to_string(),
        organization: "Personal".to_string(),
        made_ms: 1,
        expires_ms: 2,
    };
    r.consent.store().add_say_grant(&old).expect("an old one");
    r.card_of(&say(&r, "other"));
    assert_eq!(sent(&r), 0);
}

#[test]
fn removing_either_session_ends_the_grant() {
    for gone in ["other", "parent"] {
        let r = rig(&format!("grant-gone-{gone}"));
        granted(&r);
        r.asks.session_removed(gone);
        assert!(r.consent.store().say_grants(0).expect("grants").is_empty());
    }
}

#[test]
fn a_grant_keeps_the_thirty_an_hour_limit_and_a_dry_run_uses_none() {
    let r = rig("grant-limit");
    granted(&r);
    for _ in 0..40 {
        let dry = r
            .call(
                ops::SESSION_SAY,
                json!({"id": "other", "text": TEXT, "dryRun": true}),
            )
            .expect("dry");
        assert_eq!(dry["would"], json!("apply"), "{dry}");
        assert!(dry["grant"]["id"].is_string());
    }
    assert_eq!(sent(&r), 1);
    for _ in 0..30 {
        assert_eq!(say(&r, "other")["free"], json!(true));
    }
    let over = r
        .call(ops::SESSION_SAY, json!({"id": "other", "text": TEXT}))
        .unwrap_err();
    assert_eq!(reason(&over), "busy");
    r.make_child("kid", "parent");
    let child = r
        .call(ops::SESSION_SAY, json!({"id": "kid", "text": TEXT}))
        .unwrap_err();
    assert_eq!(reason(&child), "busy", "one limit for both");
}

#[test]
fn only_the_app_makes_a_grant_and_only_for_a_verified_sender() {
    let r = rig("grant-app");
    let card = r.card_of(&say(&r, "other"));
    let body = json!({"consentId": card, "decision": "allow", "for": "8h"});
    let refused = r
        .consent
        .call(&agent_caller(), ops::CONSENT_ANSWER, &body)
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert!(answer(&r, &card, "1d").is_err());
    assert!(r.consent.store().say_grants(0).expect("grants").is_empty());
    assert_eq!(r.cards(), 1, "a refused answer leaves the card");

    let r = rig("grant-unverified");
    let mut who = parent();
    who.verified = false;
    as_session(&r, who);
    let card = r.card_of(&say(&r, "other"));
    let refused = answer(&r, &card, "8h").unwrap_err();
    assert_eq!(reason(&refused), "no_grant");
    assert!(r.consent.store().say_grants(0).expect("grants").is_empty());

    let r = rig("grant-halt");
    let reply = r
        .call(ops::SESSION_HALT, json!({"id": "other", "how": "stop"}))
        .expect("asks");
    let card = r.card_of(&reply);
    assert_eq!(reason(&answer(&r, &card, "8h").unwrap_err()), "no_grant");
}

#[test]
fn a_session_sees_and_ends_only_its_own_grants() {
    let r = rig("grant-list");
    let grant = granted(&r);
    let listed = r.call(ops::SESSION_GRANTS, json!({})).expect("list");
    assert_eq!(listed["grants"][0]["to"], json!("other"));
    let mut receiver = parent();
    receiver.session = Some("other".to_string());
    as_session(&r, receiver);
    let listed = r.call(ops::SESSION_GRANTS, json!({})).expect("list");
    assert_eq!(listed["grants"].as_array().map(Vec::len), Some(1));
    let mut stranger = parent();
    stranger.session = Some("grand".to_string());
    as_session(&r, stranger);
    let listed = r.call(ops::SESSION_GRANTS, json!({})).expect("list");
    assert_eq!(listed["grants"], json!([]));
    let refused = r
        .call(ops::SESSION_GRANTS_END, json!({"id": grant}))
        .unwrap_err();
    assert_eq!(reason(&refused), "no_grant");
    let all = r
        .asks
        .call(&app(), ops::SESSION_GRANTS, &json!({}))
        .expect("the app sees all");
    assert_eq!(all["grants"].as_array().map(Vec::len), Some(1));
}

#[test]
fn a_grant_is_audited_with_its_id_and_never_the_text() {
    let r = rig("grant-audit");
    let grant = granted(&r);
    say(&r, "other");
    r.call(ops::SESSION_GRANTS_END, json!({"id": grant}))
        .expect("end");
    let lines = format!("{:?}", r.sink.events());
    let marks = lines.matches("agent.say_grant").count();
    assert_eq!(marks, 3, "made, used, ended: {lines}");
    assert!(lines.contains(&grant));
    assert!(!lines.contains(TEXT));
}
