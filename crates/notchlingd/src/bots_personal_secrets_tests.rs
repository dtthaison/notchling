use std::collections::HashMap;
use std::sync::Arc;

use notchling_engine::consent::{phone_may_allow, BOT_CHANGE};
use notchling_engine::organizations::PERSONAL_ID;
use notchling_local_api::{ops, ApiError, Caller, ClientKind, OpSpec, Tier};
use serde_json::{json, Value};

use super::super::tests::{app, held, installed, reason, root};
use super::super::PersonalOps;
use crate::bots_broker::{Broker, PinnedLauncher, SecretSource};
use crate::cited::Cited;
use crate::op_group::OpGroup;

const TOKEN: &str = "ntn_PLANTED_c0ffee1234abcd";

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
            ("notion-assistant".to_string(), TOKEN.to_string()),
            ("short".to_string(), "1234567".to_string()),
        ]))),
        Arc::new(PinnedLauncher),
        Arc::new(|| 1_000),
    ))
}

fn allow(ops: &Arc<PersonalOps>, row_change: &Value, id: &str) -> Result<Value, ApiError> {
    let op = row_change["apply"]["op"].as_str().expect("op").to_string();
    let mut args = row_change["apply"]["args"].clone();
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

#[test]
fn an_agent_asks_to_share_and_only_the_mac_allows_it() {
    let r = root();
    let cards = crate::setup_testkit::cards("personal-secret-share");
    cards.who.lock().expect("who").organization = Some(PERSONAL_ID.to_string());
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.bind_broker(broker(&r.0));
    let opened = ops
        .call(
            &agent(),
            ops::BOTS_SECRET_SHARE_REQUEST,
            &json!({"bot": "assistant", "entry": "notion-assistant", "connector": "notion"}),
        )
        .expect("card");
    assert_eq!(opened["applied"], false);
    let id = opened["card"]["request"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    let row = cards.consent.get_row(&id).expect("row");
    assert_eq!(row.kind, BOT_CHANGE);
    assert!(
        !phone_may_allow(&row.kind, &row.change),
        "Allow is on the Mac only"
    );
    let before = ops
        .call(
            &agent(),
            ops::BOTS_SECRET_LIST,
            &json!({"bot": "assistant"}),
        )
        .expect("list");
    assert_eq!(before["rules"].as_array().map(Vec::len), Some(0));
    assert_eq!(before["pending"].as_array().map(Vec::len), Some(1));
    let done = allow(&ops, &row.change, &id).expect("allowed");
    assert_eq!(done["applied"], true);
    let listed = ops
        .call(
            &agent(),
            ops::BOTS_SECRET_LIST,
            &json!({"bot": "assistant"}),
        )
        .expect("list");
    assert_eq!(listed["rules"][0]["entry"], "notion-assistant");
    assert_eq!(listed["rules"][0]["connector"], "notion");
    assert!(listed["rules"][0]["until_ms"].is_i64());
    let uses = ops
        .call(
            &agent(),
            ops::VAULT_USES,
            &json!({"entry": "notion-assistant"}),
        )
        .expect("uses");
    assert_eq!(uses["bots"][0]["bot"], "assistant");
    assert_eq!(uses["owner"]["kind"], "personal");
    for v in [&listed, &uses, &opened] {
        assert!(!v.to_string().contains(TOKEN), "never a value");
    }
    let revoked = ops
        .call(
            &agent(),
            ops::BOTS_SECRET_REVOKE,
            &json!({"bot": "assistant", "entry": "notion-assistant"}),
        )
        .expect("revoke");
    assert_eq!(revoked["revoked"], 1);
    let after = ops
        .call(
            &agent(),
            ops::BOTS_SECRET_LIST,
            &json!({"bot": "assistant"}),
        )
        .expect("list");
    assert_eq!(after["rules"].as_array().map(Vec::len), Some(0));
}

#[test]
fn a_short_missing_or_unknown_share_is_refused() {
    let r = root();
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_broker(broker(&r.0));
    let ask = |entry: &str, connector: &str| {
        ops.call(
            &app(),
            ops::BOTS_SECRET_SHARE_REQUEST,
            &json!({"bot": "assistant", "entry": entry, "connector": connector}),
        )
    };
    let err = ask("short", "notion").expect_err("short");
    assert_eq!(reason(&err), Some("secret_too_short"));
    let err = ask("nothing-here", "notion").expect_err("missing");
    assert_eq!(reason(&err), Some("secret_not_found"));
    let err = ask("notion-assistant", "slack").expect_err("connector");
    assert_eq!(reason(&err), Some("connector_unknown"));
    let done = ask("notion-assistant", "gmail").expect("the app allows at once");
    assert_eq!(done["applied"], true);
}

#[test]
fn the_secret_ops_have_the_narrowest_tier() {
    let r = root();
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    assert_eq!(ops.spec(ops::BOTS_SECRET_LIST), Some(OpSpec::AGENT_READ));
    assert_eq!(ops.spec(ops::VAULT_USES), Some(OpSpec::AGENT_READ));
    assert_eq!(
        ops.spec(ops::BOTS_SECRET_SHARE_REQUEST),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(ops.spec(ops::BOTS_SECRET_REVOKE), Some(OpSpec::AGENT_ACTS));
    assert_eq!(ops.spec(ops::BOTS_SECRET_SHARE), Some(OpSpec::APP));
    let err = ops
        .call(&app(), ops::BOTS_SECRET_LIST, &json!({}))
        .expect_err("no broker");
    assert_eq!(reason(&err), Some("broker_unavailable"));
}
