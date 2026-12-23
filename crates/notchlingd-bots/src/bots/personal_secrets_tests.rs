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
    let shown = format!("{} {} {}", row.target, row.change, row.facts);
    assert!(
        shown.contains("on this-mac · routines may use it too"),
        "{shown}"
    );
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

struct Later {
    values: std::sync::Mutex<HashMap<String, String>>,
    forms: std::sync::Mutex<Vec<Value>>,
    refuse: bool,
}

impl SecretSource for Later {
    fn value(&self, entry: &str) -> Option<String> {
        self.values.lock().expect("values").get(entry).cloned()
    }
    fn ask_form(&self, _caller: &Caller, args: &Value) -> Option<Result<Value, ApiError>> {
        self.forms.lock().expect("forms").push(args.clone());
        Some(match self.refuse {
            true => Err(ApiError::bad_request("vault off")),
            false => Ok(json!({"state": "pending"})),
        })
    }
}

fn later(refuse: bool) -> Arc<Later> {
    Arc::new(Later {
        values: std::sync::Mutex::new(HashMap::from([(
            "notion-assistant".to_string(),
            TOKEN.to_string(),
        )])),
        forms: std::sync::Mutex::new(Vec::new()),
        refuse,
    })
}

fn with_source(dir: &std::path::Path, source: Arc<Later>) -> Arc<Broker> {
    Arc::new(Broker::new(
        dir.join("bots").join("secrets.json"),
        source,
        Arc::new(PinnedLauncher),
        Arc::new(|| 1_000),
    ))
}

fn ask_own(ops: &Arc<PersonalOps>, name: &str) -> Result<Value, ApiError> {
    ops.call(
        &app(),
        ops::BOTS_SECRET_REQUEST,
        &json!({"bot": "assistant", "name": name, "connector": "notion"}),
    )
}

fn list_of(ops: &Arc<PersonalOps>) -> Value {
    ops.call(&app(), ops::BOTS_SECRET_LIST, &json!({"bot": "assistant"}))
        .expect("list")
}

#[test]
fn a_bot_asks_for_its_own_secret_on_the_vault_form_and_keeps_it_until_revoked() {
    let r = root();
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    let source = later(false);
    ops.bind_broker(with_source(&r.0, source.clone()));
    let asked = ask_own(&ops, "notion-bot").expect("asked");
    assert!(asked["request"]
        .as_str()
        .is_some_and(|id| id.starts_with("own-")));
    let forms = source.forms.lock().expect("forms").clone();
    assert_eq!(forms.len(), 1);
    assert_eq!(forms[0]["name"], "notion-bot");
    let before = list_of(&ops);
    assert_eq!(before["rules"].as_array().map(Vec::len), Some(0));
    assert_eq!(before["owned"], json!(["notion-bot"]));
    source
        .values
        .lock()
        .expect("values")
        .insert("notion-bot".into(), "ntn_saved_by_user_42".into());
    let after = list_of(&ops);
    let rules = after["rules"].as_array().expect("rules");
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0]["entry"], "notion-bot");
    assert!(rules[0]["until_ms"].is_null());
    assert!(!after.to_string().contains("ntn_saved_by_user_42"));
    let taken = ask_own(&ops, "notion-assistant").expect_err("taken");
    assert_eq!(reason(&taken), Some("secret_name_taken"));
    assert_eq!(ops.spec(ops::BOTS_SECRET_REQUEST), Some(OpSpec::AGENT_ACTS));
}

#[test]
fn a_refused_form_leaves_no_claim_behind() {
    let r = root();
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_broker(with_source(&r.0, later(true)));
    assert!(ask_own(&ops, "notion-bot").is_err());
    let list = list_of(&ops);
    assert_eq!(list["owned"], json!([]));
    assert_eq!(list["pending"], json!([]));
}

fn clocked(
    dir: &std::path::Path,
    source: Arc<Later>,
    at: Arc<std::sync::atomic::AtomicI64>,
) -> Arc<Broker> {
    Arc::new(Broker::new(
        dir.join("bots").join("secrets.json"),
        source,
        Arc::new(PinnedLauncher),
        Arc::new(move || at.load(std::sync::atomic::Ordering::SeqCst)),
    ))
}

#[test]
fn an_own_request_expires_and_a_settled_or_short_one_raises_a_notice() {
    use super::OWN_EXPIRES_MS;
    use crate::bots_secret_notices::OWN_PREFIX_NOTICE;
    let r = root();
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    let source = later(false);
    let at = Arc::new(std::sync::atomic::AtomicI64::new(1_000));
    let broker = clocked(&r.0, source.clone(), at.clone());
    let told: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let sink = told.clone();
    broker.bind_notices(Arc::new(move |item| {
        sink.lock().expect("told").push(item.title)
    }));
    ops.bind_broker(broker);
    ask_own(&ops, "notion-old").expect("asked");
    at.store(1_000 + OWN_EXPIRES_MS, std::sync::atomic::Ordering::SeqCst);
    let after = list_of(&ops);
    assert_eq!(after["owned"], json!([]));
    assert_eq!(after["pending"], json!([]));
    let set = |name: &str, value: &str| {
        source
            .values
            .lock()
            .expect("values")
            .insert(name.into(), value.into());
    };
    set("notion-old", "ntn_saved_much_later_42");
    assert_eq!(list_of(&ops)["rules"].as_array().map(Vec::len), Some(0));
    ask_own(&ops, "notion-late").expect("asked");
    at.store(
        1_000 + 2 * OWN_EXPIRES_MS,
        std::sync::atomic::Ordering::SeqCst,
    );
    set("notion-late", "ntn_saved_after_it_ended_42");
    let late = list_of(&ops);
    assert_eq!(late["rules"].as_array().map(Vec::len), Some(0));
    assert_eq!(late["owned"], json!([]));
    assert_eq!(late["pending"], json!([]));
    at.store(1_000, std::sync::atomic::Ordering::SeqCst);
    ask_own(&ops, "notion-short").expect("asked");
    set("notion-short", "1234567");
    let short = list_of(&ops);
    assert_eq!(short["owned"], json!([]));
    assert_eq!(short["rules"].as_array().map(Vec::len), Some(0));
    ask_own(&ops, "notion-new").expect("asked");
    set("notion-new", "ntn_saved_by_user_42");
    assert_eq!(list_of(&ops)["rules"].as_array().map(Vec::len), Some(1));
    let titles = told.lock().expect("told").clone();
    assert_eq!(titles.len(), 2, "{titles:?}");
    assert!(titles[0].contains("too short"));
    assert!(titles[1].contains("can now use notion-new"));
    assert!(!OWN_PREFIX_NOTICE.is_empty());
}

#[test]
fn the_mac_may_keep_a_share_to_the_users_own_chats_but_not_widen_one() {
    let r = root();
    let cards = crate::setup_testkit::cards("personal-secret-narrow");
    cards.who.lock().expect("who").organization = Some(PERSONAL_ID.to_string());
    let (spawn, _jobs) = held();
    let ops = installed(&r.0, spawn);
    ops.bind_consent(cards.consent.clone());
    ops.bind_broker(broker(&r.0));
    let ask = |owner_only: bool| {
        let opened = ops
            .call(
                &agent(),
                ops::BOTS_SECRET_SHARE_REQUEST,
                &json!({"bot": "assistant", "entry": "notion-assistant", "connector": "notion",
                    "ownerTurnsOnly": owner_only}),
            )
            .expect("card");
        let id = opened["card"]["request"]["id"]
            .as_str()
            .expect("id")
            .to_string();
        let row = cards.consent.get_row(&id).expect("row");
        (id, row.change)
    };
    let (id, mut change) = ask(false);
    assert_eq!(change["apply"]["args"]["ownerTurnsOnly"], false);
    change["apply"]["args"]["ownerTurnsOnly"] = json!(true);
    let done = allow(&ops, &change, &id).expect("allowed");
    assert_eq!(done["ownerTurnsOnly"], true);
    let (id, mut change) = ask(true);
    change["apply"]["args"]["ownerTurnsOnly"] = json!(false);
    let err = allow(&ops, &change, &id).expect_err("widened");
    assert_eq!(reason(&err), Some("needs_consent"));
}
