use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use notchling_engine::bots::channels::telegram::{Decision, Event, Update};
use notchling_engine::consent::phone_may_allow;
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{ops, ApiError, Caller, ClientKind, OpSpec, Tier};
use serde_json::{json, Value};

use super::super::tests::{held, installed, reason, root};
use super::super::PersonalOps;
use super::cards_since;
use crate::bots_broker::{Broker, PinnedLauncher, SecretSource};
use crate::cited::Cited;
use crate::op_group::OpGroup;

const TOKEN: &str = "123456:PLANTED_telegram_token";

struct Values(HashMap<String, String>);

impl SecretSource for Values {
    fn value(&self, entry: &str) -> Option<String> {
        self.0.get(entry).cloned()
    }
}

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Node,
        peer: None,
        pid: Some(7),
    }
}

fn broker(dir: &std::path::Path) -> Arc<Broker> {
    Arc::new(Broker::new(
        dir.join("bots").join("secrets.json"),
        Arc::new(Values(HashMap::from([
            ("telegram-assistant".to_string(), TOKEN.to_string()),
            ("telegram-other".to_string(), TOKEN.to_string()),
        ]))),
        Arc::new(PinnedLauncher),
        Arc::new(|| 1_000),
    ))
}

fn allow(ops: &Arc<PersonalOps>, change: &Value, id: &str) -> Result<Value, ApiError> {
    let op = change["apply"]["op"].as_str().expect("op").to_string();
    let mut args = change["apply"]["args"].clone();
    args["consentId"] = json!(id);
    assert!(ops.claims(&op, &args));
    let inner = ops.clone();
    let run_op = op.clone();
    ops.apply(
        &crate::consent_testkit::app_caller(),
        &op,
        &args,
        &move |a| inner.call(&crate::consent_testkit::app_caller(), &run_op, a),
    )
}

fn card_id(opened: &Value) -> String {
    opened["card"]["request"]["id"]
        .as_str()
        .expect("id")
        .to_string()
}

fn list(ops: &Arc<PersonalOps>) -> Value {
    ops.call(&agent(), ops::BOTS_CHANNELS, &json!({"bot": "assistant"}))
        .expect("list")
}

#[test]
fn an_agent_asks_and_only_the_mac_connects_and_pairs_telegram() {
    let r = root();
    let cards = crate::setup_testkit::cards("personal-channel");
    cards.who.lock().expect("who").organization = Some(PERSONAL_ID.to_string());
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    let b = broker(&r.0);
    let told: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = told.clone();
    b.bind_notices(Arc::new(move |item| {
        sink.lock().expect("told").push(item.detail.clone());
    }));
    ops.bind_broker(b.clone());

    let opened = ops
        .call(
            &agent(),
            ops::BOTS_CHANNEL_REQUEST,
            &json!({"bot": "assistant", "kind": "telegram", "entry": "telegram-assistant"}),
        )
        .expect("card");
    assert_eq!(opened["applied"], false);
    let id = card_id(&opened);
    let row = cards.consent.get_row(&id).expect("row");
    let shown = format!("{} {} {}", row.target, row.change, row.facts);
    assert!(
        shown.contains("Replies and cards are sent to Telegram."),
        "{shown}"
    );
    assert!(!phone_may_allow(&row.kind, &row.change));
    assert_eq!(list(&ops)["pending"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        allow(&ops, &row.change, &id).expect("allowed")["applied"],
        true
    );

    let listed = list(&ops);
    assert_eq!(listed["channels"][0]["kind"], "telegram");
    assert_eq!(listed["channels"][0]["paired"], false);
    assert_eq!(listed["channels"][0]["pairing"], false);
    assert!(listed["kinds"]
        .as_array()
        .expect("kinds")
        .contains(&json!("phone")));

    let again = ops.call(
        &agent(),
        ops::BOTS_CHANNEL_REQUEST,
        &json!({"bot": "assistant", "kind": "telegram", "entry": "telegram-other"}),
    );
    assert_eq!(reason(&again.expect_err("refused")), Some("channel_taken"));

    let asked = ops
        .call(
            &agent(),
            ops::BOTS_CHANNEL_PAIR_REQUEST,
            &json!({"bot": "assistant"}),
        )
        .expect("pair card");
    assert_eq!(asked["applied"], false);
    assert!(!asked.to_string().contains("/pair "));
    let pair_id = card_id(&asked);
    let pair_row = cards.consent.get_row(&pair_id).expect("row");
    assert!(!phone_may_allow(&pair_row.kind, &pair_row.change));
    let done = allow(&ops, &pair_row.change, &pair_id).expect("paired");
    assert_eq!(done["pairing"], true);
    let detail = told.lock().expect("told").last().cloned().expect("notice");
    let code = detail
        .split("/pair ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .expect("code")
        .to_string();
    assert!(!done.to_string().contains(&code));
    assert_eq!(list(&ops)["channels"][0]["pairing"], true);

    let mut pairing = b
        .read_book()
        .rules
        .iter()
        .find_map(|r| r.telegram.clone())
        .expect("pairing");
    let from = |id: i64, user: i64, text: &str| Update {
        id,
        sender: Some(user),
        event: Event::Text(text.into()),
        handle: None,
        sent_ms: 0,
    };
    assert!(pairing.accept(from(1, 9, "/pair wrong"), 2_000) == Decision::Drop);
    assert!(pairing.accept(from(2, 42, &format!("/pair {code}")), 2_000) == Decision::Paired);
    assert!(pairing.accept(from(3, 9, "hello"), 2_000) == Decision::Drop);
    assert!(
        pairing.accept(from(4, 42, "hello"), 2_000) == Decision::Owner(Event::Text("hello".into()))
    );

    for v in [&opened, &listed, &asked, &done, &list(&ops)] {
        assert!(!v.to_string().contains(TOKEN), "never a token");
    }
    let removed = ops
        .call(
            &agent(),
            ops::BOTS_CHANNEL_REMOVE,
            &json!({"bot": "assistant"}),
        )
        .expect("remove");
    assert_eq!(removed["removed"], 1);
    assert_eq!(list(&ops)["channels"].as_array().map(Vec::len), Some(0));
    let unpaired = ops.call(
        &agent(),
        ops::BOTS_CHANNEL_PAIR_REQUEST,
        &json!({"bot": "assistant"}),
    );
    assert_eq!(
        reason(&unpaired.expect_err("refused")),
        Some("channel_missing")
    );
}

#[test]
fn the_channel_ops_have_the_narrowest_tier() {
    let r = root();
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    assert_eq!(ops.spec(ops::BOTS_CHANNELS), Some(OpSpec::AGENT_READ));
    for op in [
        ops::BOTS_CHANNEL_REQUEST,
        ops::BOTS_CHANNEL_PAIR_REQUEST,
        ops::BOTS_CHANNEL_REMOVE,
    ] {
        assert_eq!(ops.spec(op), Some(OpSpec::AGENT_ACTS), "{op}");
    }
    for op in [ops::BOTS_CHANNEL_ADD, ops::BOTS_CHANNEL_PAIR] {
        assert_eq!(ops.spec(op), Some(OpSpec::APP), "{op}");
    }
}

#[test]
fn only_a_kind_telegram_can_be_asked_for() {
    let r = root();
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    let cards = crate::setup_testkit::cards("personal-channel-kind");
    cards.who.lock().expect("who").organization = Some(PERSONAL_ID.to_string());
    ops.bind_consent(cards.consent.clone());
    ops.bind_broker(broker(&r.0));
    let asked = ops.call(
        &agent(),
        ops::BOTS_CHANNEL_REQUEST,
        &json!({"bot": "assistant", "kind": "zalo", "entry": "telegram-assistant"}),
    );
    assert_eq!(reason(&asked.expect_err("refused")), Some("channel_kind"));
    let missing = ops.call(
        &agent(),
        ops::BOTS_CHANNEL_REQUEST,
        &json!({"bot": "assistant", "kind": "telegram", "entry": "nope"}),
    );
    assert_eq!(
        reason(&missing.expect_err("refused")),
        Some("secret_not_found")
    );
}

#[test]
fn only_pending_actions_from_this_turn_become_cards() {
    let listed = json!({"actions": [
        {"tool": "gmail.send", "state": "pending", "at": 10},
        {"tool": "notion.add", "state": "pending", "at": 4},
        {"tool": "gmail.draft", "state": "done", "at": 12},
        {"tool": "notion.update", "state": "pending", "at": 11, "payload": "secret body"}
    ]});
    assert_eq!(cards_since(&listed, 5), vec!["gmail.send", "notion.update"]);
    assert!(cards_since(&json!({}), 0).is_empty());
}
