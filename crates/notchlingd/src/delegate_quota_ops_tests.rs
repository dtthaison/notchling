use crate::delegate_quota_ops::{codex_scope, QuotaOps};
use crate::limits_ops::LIMITS_SET_MODE;
use crate::limits_ops_tests::{rig, NOW};
use crate::switches::{SwitchFlag, ACCOUNTS, ACCOUNTS_OFF};
use notchling_engine::delegate::options::Tool;
use notchling_engine::limits::mode::{LimitConfig, CODEX};
use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
use notchling_engine::limits::sources::{ProviderAccountInfo, ProviderSource};
use notchling_local_api::wire::ops::{DELEGATE_QUOTA, DELEGATE_QUOTA_STATUS};
use notchling_local_api::OpSpec;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

struct Accounts(Mutex<&'static str>);

impl ProviderSource for Accounts {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<ProviderAccountInfo> {
        ["first", "second"]
            .into_iter()
            .map(|id| ProviderAccountInfo {
                id: id.into(),
                email: format!("{id}@example.invalid"),
                needs_login: false,
                switchable: true,
            })
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        Some((*self.0.lock().unwrap()).into())
    }

    fn usage_report(&self, _: &str) -> Option<UsageReport> {
        Some(UsageReport {
            groups: vec![Group {
                name: Some("Gemini Models".into()),
                bars: vec![Bar {
                    projected: false,
                    label: "5h".into(),
                    kind: BarKind::Session,
                    percent: 61.0,
                    resets_at: None,
                }],
            }],
            fetched: NOW,
        })
    }

    fn switch_to(&self, id: &str) -> Result<(), String> {
        assert_eq!(id, "second");
        *self.0.lock().unwrap() = "second";
        Ok(())
    }
}

fn hit(account: &Value) -> Value {
    json!({"tool": "agy", "account": account, "model": "gemini-4-carbon",
           "hit": {"label": "individual", "resetsIn": 16860}})
}

#[test]
fn the_agent_op_reports_a_fact_and_the_watcher_completes_it() {
    let (_tmp, flag, _, limits) = rig();
    assert_eq!(limits.spec(DELEGATE_QUOTA), Some(OpSpec::AGENT_ACTS));
    assert_eq!(limits.spec(DELEGATE_QUOTA_STATUS), Some(OpSpec::AGENT_READ));
    let accounts = Arc::new(Accounts(Mutex::new("first")));
    limits.set_antigravity(accounts.clone(), Box::new(|| true));
    assert_eq!(
        limits.call(DELEGATE_QUOTA, &hit(&json!("first"))).unwrap()["progress"]["state"],
        "ignored"
    );
    flag.set(true);
    limits
        .call(
            LIMITS_SET_MODE,
            &json!({"provider":"antigravity","mode":"off"}),
        )
        .unwrap();
    assert_eq!(
        limits.call(DELEGATE_QUOTA, &hit(&json!("first"))).unwrap()["progress"]["state"],
        "ignored"
    );
    limits
        .call(
            LIMITS_SET_MODE,
            &json!({"provider":"antigravity","mode":"notifyAndSwitch"}),
        )
        .unwrap();
    let initial = limits
        .call(DELEGATE_QUOTA_STATUS, &json!({"tool":"agy"}))
        .unwrap();
    let report = limits
        .call(DELEGATE_QUOTA, &hit(&initial["account"]))
        .unwrap();
    assert_eq!(report["progress"]["state"], "pending");
    assert_eq!(accounts.active_id().as_deref(), Some("first"));
    assert_eq!(
        limits
            .call(DELEGATE_QUOTA, &hit(&initial["account"]))
            .unwrap(),
        report
    );
    limits.tick_at(NOW);
    let status = limits
        .call(
            DELEGATE_QUOTA_STATUS,
            &json!({"tool":"agy","id":report["id"]}),
        )
        .unwrap();
    assert_eq!(status, json!({"state":"switched","account":"second"}));
}

#[test]
fn hits_survive_reopening_the_node_store_and_codex_requires_the_same_home() {
    let (tmp, _, _, _) = rig();
    let codex_home = tmp.path("codex");
    let accounts = Arc::new(Accounts(Mutex::new("first")));
    let scope = codex_scope(&codex_home);
    let flag = SwitchFlag::off(ACCOUNTS, ACCOUNTS_OFF);
    flag.set(true);
    let cfg = LimitConfig::in_memory();
    let ops = QuotaOps::open(tmp.root().to_owned(), &codex_home);
    ops.register(Tool::Codex, accounts.clone());
    let current = json!({"tool":"codex","scope":scope});
    assert!(ops
        .call(
            DELEGATE_QUOTA_STATUS,
            &json!({"tool":"codex","scope":"other"}),
            &flag,
            &cfg,
            NOW
        )
        .unwrap()
        .is_null());
    let initial = ops
        .call(DELEGATE_QUOTA_STATUS, &current, &flag, &cfg, NOW)
        .unwrap();
    let account = initial["account"].as_str().unwrap();
    assert!(account.starts_with("acct-"));
    let report = json!({"tool":"codex","scope":scope,"account":account,"hit":{"label":"credits"}});
    assert_eq!(
        ops.call(DELEGATE_QUOTA, &report, &flag, &cfg, NOW).unwrap()["progress"]["state"],
        "ignored"
    );
    assert_eq!(cfg.mode(&CODEX).as_str(), "notify");
    drop(ops);
    let reopened = QuotaOps::open(tmp.root().to_owned(), &codex_home);
    reopened.register(Tool::Codex, accounts);
    let check = |at| {
        reopened
            .call(DELEGATE_QUOTA_STATUS, &current, &flag, &cfg, at)
            .unwrap()
    };
    assert_eq!(
        check(NOW + 10.0)["hits"][0]["out"]["what"],
        "out of credits"
    );
    assert_eq!(
        check(NOW + 5.0 * 3600.0),
        json!({"account":account,"hits":[]})
    );
}

#[test]
fn cleared_removes_a_recorded_hit_from_the_status_snapshot() {
    let (tmp, _, _, _) = rig();
    let codex_home = tmp.path("codex");
    let accounts = Arc::new(Accounts(Mutex::new("first")));
    let flag = SwitchFlag::off(ACCOUNTS, ACCOUNTS_OFF);
    flag.set(true);
    let cfg = LimitConfig::in_memory();
    let ops = QuotaOps::open(tmp.root().to_owned(), &codex_home);
    ops.register(Tool::Agy, accounts);
    let status = json!({"tool": "agy"});
    let initial = ops
        .call(DELEGATE_QUOTA_STATUS, &status, &flag, &cfg, NOW)
        .unwrap();
    let account = initial["account"].as_str().unwrap();
    ops.call(DELEGATE_QUOTA, &hit(&json!(account)), &flag, &cfg, NOW)
        .unwrap();
    assert_eq!(
        ops.call(DELEGATE_QUOTA_STATUS, &status, &flag, &cfg, NOW + 1.0)
            .unwrap()["hits"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let clear_args =
        json!({"tool": "agy", "account": account, "model": "gemini-4-carbon", "cleared": true});
    flag.set(false);
    assert_eq!(
        ops.call(DELEGATE_QUOTA, &clear_args, &flag, &cfg, NOW + 1.0)
            .unwrap(),
        json!({"progress": {"state": "ignored"}})
    );
    flag.set(true);
    assert_eq!(
        ops.call(DELEGATE_QUOTA, &clear_args, &flag, &cfg, NOW + 2.0)
            .unwrap(),
        json!({"progress": {"state": "ignored"}, "cleared": true})
    );
    assert_eq!(
        ops.call(DELEGATE_QUOTA_STATUS, &status, &flag, &cfg, NOW + 2.0)
            .unwrap(),
        json!({"account": account, "hits": []})
    );
}

#[test]
fn cleared_with_an_unknown_account_clears_nothing() {
    let (tmp, _, _, _) = rig();
    let codex_home = tmp.path("codex");
    let accounts = Arc::new(Accounts(Mutex::new("first")));
    let flag = SwitchFlag::off(ACCOUNTS, ACCOUNTS_OFF);
    flag.set(true);
    let cfg = LimitConfig::in_memory();
    let ops = QuotaOps::open(tmp.root().to_owned(), &codex_home);
    ops.register(Tool::Agy, accounts);
    let status = json!({"tool": "agy"});
    let initial = ops
        .call(DELEGATE_QUOTA_STATUS, &status, &flag, &cfg, NOW)
        .unwrap();
    let account = initial["account"].as_str().unwrap();
    ops.call(DELEGATE_QUOTA, &hit(&json!(account)), &flag, &cfg, NOW)
        .unwrap();
    let reply = ops
        .call(
            DELEGATE_QUOTA,
            &json!({"tool": "agy", "account": "acct-unknown", "model": "gemini-4-carbon", "cleared": true}),
            &flag,
            &cfg,
            NOW + 2.0,
        )
        .unwrap();
    assert_eq!(
        reply,
        json!({"progress": {"state": "ignored"}, "cleared": false})
    );
    assert_eq!(
        ops.call(DELEGATE_QUOTA_STATUS, &status, &flag, &cfg, NOW + 2.0)
            .unwrap()["hits"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn the_login_listing_needs_the_callers_codex_home_and_says_off_and_reachable() {
    let (tmp, _, _, _) = rig();
    let codex_home = tmp.path("codex");
    let scope = codex_scope(&codex_home);
    let mut store =
        notchling_engine::settings::Settings::open(&tmp.root().join("settings.json")).unwrap();
    store
        .set("delegateCodexAccounts", json!(["first"]))
        .unwrap();
    let cfg = LimitConfig::in_memory();
    let ops = QuotaOps::open(tmp.root().to_owned(), &codex_home);
    ops.register(Tool::Codex, Arc::new(Accounts(Mutex::new("first"))));
    assert!(ops.reports(Tool::Codex, &cfg, Some("other")).is_empty());
    assert!(ops.reports(Tool::Codex, &cfg, None).is_empty());
    let rows = ops.reports(Tool::Codex, &cfg, Some(&scope));
    let seen: Vec<(&str, bool, bool, bool)> = rows
        .iter()
        .map(|r| (r.id.as_str(), r.active, r.off, r.reachable))
        .collect();
    assert_eq!(
        seen,
        vec![("first", true, false, true), ("second", false, true, false)]
    );
}
