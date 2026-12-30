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
fn the_agent_op_names_a_private_seat_and_keeps_the_shared_login() {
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
    assert_eq!(report["progress"]["state"], "switched");
    assert_eq!(accounts.active_id().as_deref(), Some("first"));
    limits.tick_at(NOW);
    assert_eq!(accounts.active_id().as_deref(), Some("first"));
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

#[test]
fn codex_hit_picks_again_after_no_room_without_an_idle_process_check() {
    let (_tmp, flag, _, limits) = rig();
    let accounts = Arc::new(Accounts(Mutex::new("first")));
    limits.set_codex(accounts.clone(), Box::new(|| false));
    flag.set(true);
    limits
        .call(
            LIMITS_SET_MODE,
            &json!({"provider":"codex","mode":"notifyAndSwitch"}),
        )
        .unwrap();
    let report = |id: &str| {
        limits
            .call(
                DELEGATE_QUOTA,
                &json!({
                    "tool":"codex", "account": id, "model":"gpt-6", "hit":{"label":"credits"}
                }),
            )
            .unwrap()
    };
    let first = report("first");
    assert_eq!(
        first["progress"],
        json!({"state":"switched","account":"second"})
    );
    let full = report("second");
    assert_eq!(
        full["progress"],
        json!({"state":"noRoom","tried":["first","second"]})
    );
    let cleared = limits
        .call(
            DELEGATE_QUOTA,
            &json!({
                "tool":"codex", "account":"first", "model":"gpt-6", "cleared":true
            }),
        )
        .unwrap();
    assert_eq!(cleared["cleared"], true);
    let later = report("second");
    assert_ne!(later["id"], full["id"]);
    assert_eq!(
        later["progress"],
        json!({"state":"switched","account":"first"})
    );
    assert_eq!(*accounts.0.lock().unwrap(), "first");
}

#[test]
fn codex_home_requires_the_matching_scope_switch_and_locked_request() {
    use crate::limits_sources::ProviderLimits;
    use crate::providers_ops_tests::codex_login;
    use notchling_engine::accounts::codex::store::delegate::{home, request};
    use notchling_engine::accounts::codex::{CodexDeps, CodexPaths, CodexStore};
    use notchling_engine::accounts::generic_password::FakeKeychain;
    use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
    use notchling_engine::delegate::quota_switch::try_gate;
    use notchling_engine::limits::mode::LimitMode;
    use notchling_engine::providers::{AccountProvider, FakeHttp};
    use std::fs;

    let (tmp, flag, _, _) = rig();
    flag.set(true);
    let shared = tmp.path("codex");
    fs::create_dir_all(&shared).unwrap();
    let state = tmp.path("daemon/accounts");
    let store = Arc::new(CodexStore::new(
        CodexDeps {
            keychain: Arc::new(FakeKeychain::new()),
            http: Arc::new(FakeHttp::new()),
            procs: Arc::new(FakeProcs::new().answer("/bin/ps -axo pid=,etime=,command=", "")),
            apps: Arc::new(FakeApps::new()),
            clock: Arc::new(|| NOW),
        },
        CodexPaths {
            home: shared.clone(),
            state_dir: state.clone(),
            data_dir: tmp.root().to_owned(),
        },
    ));
    let second = codex_login("fixture", "other", "workspace");
    let first = codex_login("fixture", "active", "workspace");
    for data in [&second, &first] {
        fs::write(shared.join("auth.json"), data).unwrap();
        store.sync(true);
    }
    let ops = QuotaOps::open(tmp.root().to_owned(), &shared);
    ops.register(
        Tool::Codex,
        Arc::new(ProviderLimits::new(flag.clone(), store.clone())),
    );
    assert!(ops.codex_store.set(store).is_ok());
    let config = LimitConfig::in_memory();
    let scope = codex_scope(&shared);
    let rows = ops.pool(Tool::Codex, &flag, &config, Some(&scope), NOW);
    let account = &rows.iter().find(|r| !r.active).unwrap().id;
    assert!(account.starts_with("acct-"));
    let dir = home(&state, account).unwrap();
    let call_as = |scope: &str, action: &str, nonce: &str| {
        ops.call(
            DELEGATE_QUOTA,
            &json!({
                "tool": "codex", "scope": scope, "account": account, "codexHome": action,
                "nonce": nonce
            }),
            &flag,
            &config,
            NOW,
        )
        .unwrap()
    };
    let call = |scope: &str, action: &str| call_as(scope, action, "n1");
    let denied = json!({"ok":false});
    assert!(request(&dir, false, "n1"));
    assert_eq!(call(&scope, "prepare"), denied);
    config.set_mode(&CODEX, LimitMode::NotifyAndSwitch).unwrap();
    assert_eq!(call(&scope, "prepare"), denied);
    let _lock = try_gate(&dir, Tool::Codex, true).unwrap();
    flag.set(false);
    assert_eq!(call(&scope, "prepare"), denied);
    flag.set(true);
    assert_eq!(call("wrong", "prepare"), denied);
    assert!(!dir.join("auth.json").exists());
    assert_eq!(call(&scope, "prepare"), json!({"ok":true}));
    assert!(fs::read(dir.join("auth.json")).unwrap() == second);
    assert_eq!(call(&scope, "finish"), denied);
    assert!(request(&dir, true, "late"));
    assert_eq!(call_as(&scope, "finish", "late"), denied);
    assert!(dir.join("auth.json").exists());
    assert!(request(&dir, true, "n1"));
    assert_eq!(call(&scope, "finish"), json!({"ok":true}));
    assert!(!dir.join("delegate.run").exists());
    assert!(
        dir.join("auth.json").exists(),
        "the run still holds the seat: the sweep removes the login later"
    );
    assert!(fs::read(shared.join("auth.json")).unwrap() == first);
}

#[test]
fn move_updates_agy_without_waiting_for_the_shared_login() {
    let (_tmp, flag, _, limits) = rig();
    flag.set(true);
    let accounts = Arc::new(Accounts(Mutex::new("first")));
    limits.set_antigravity(accounts.clone(), Box::new(|| false));
    limits
        .call(
            LIMITS_SET_MODE,
            &json!({"provider":"antigravity","mode":"notifyAndSwitch"}),
        )
        .unwrap();
    let reply = limits.call(DELEGATE_QUOTA, &hit(&json!("first"))).unwrap();
    assert_eq!(
        reply["progress"],
        json!({"state":"switched","account":"second"})
    );
    limits.tick_at(NOW);
    assert_eq!(accounts.active_id().as_deref(), Some("first"));
}

#[test]
fn a_hit_that_cannot_move_still_says_the_limit_was_reached() {
    let (_tmp, flag, room, limits) = rig();
    flag.set(true);
    let accounts = Arc::new(Accounts(Mutex::new("first")));
    limits.set_antigravity(accounts, Box::new(|| false));
    limits
        .call(
            LIMITS_SET_MODE,
            &json!({"provider":"antigravity","mode":"notifyAndSwitch"}),
        )
        .unwrap();
    let said = |at: f64| {
        limits.tick_at(at);
        room.named("limits.notice")
            .iter()
            .map(|n| n["text"].as_str().unwrap_or_default().to_owned())
            .collect::<Vec<_>>()
    };
    let moved = limits.call(DELEGATE_QUOTA, &hit(&json!("first"))).unwrap();
    assert_eq!(
        moved["progress"],
        json!({"state":"switched","account":"second"})
    );
    assert!(said(NOW).is_empty());
    let unmoved = limits
        .call(
            DELEGATE_QUOTA,
            &json!({"tool":"agy","account":"first","model":"gemini-4-carbon","unmoved":true}),
        )
        .unwrap();
    assert_eq!(unmoved["unmoved"], true);
    let notices = said(NOW + 1.0);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("first@"), "{notices:?}");
    assert_eq!(said(NOW + 2.0).len(), 1);
    let full = limits.call(DELEGATE_QUOTA, &hit(&json!("second"))).unwrap();
    assert_eq!(full["progress"]["state"], "noRoom");
    let notices = said(NOW + 3.0);
    assert_eq!(notices.len(), 2, "{notices:?}");
    assert!(notices[1].contains("second@"), "{notices:?}");
}

#[test]
fn move_updates_both_tools_full_windows_until_the_reported_reset() {
    let (_tmp, flag, _, limits) = rig();
    flag.set(true);
    for tool in [Tool::Codex, Tool::Agy] {
        let accounts = Arc::new(Accounts(Mutex::new("first")));
        let name = if tool == Tool::Codex {
            limits.set_codex(accounts, Box::new(|| false));
            "codex"
        } else {
            limits.set_antigravity(accounts, Box::new(|| false));
            "antigravity"
        };
        limits
            .call(
                LIMITS_SET_MODE,
                &json!({"provider":name,"mode":"notifyAndSwitch"}),
            )
            .unwrap();
        let mut report = hit(&json!("first"));
        report["tool"] = json!(tool.raw());
        report["hit"]["label"] = json!("shared");
        limits.call(DELEGATE_QUOTA, &report).unwrap();
        let rows = limits.delegate_reports(tool, None);
        let first = rows
            .iter()
            .find(|a| a.active)
            .unwrap()
            .report
            .as_ref()
            .unwrap();
        assert!(first
            .bars()
            .any(|w| w.percent == 100.0 && w.resets_at == Some(NOW + 16860.0)));
        assert!(rows
            .iter()
            .find(|a| !a.active)
            .unwrap()
            .report
            .as_ref()
            .unwrap()
            .bars()
            .all(|w| w.percent == 61.0));
    }
}

#[test]
fn move_updates_the_provider_usage_seen_by_accounts_and_the_notch() {
    use crate::providers_ops_tests::{codex_login, Rig};
    use notchling_engine::accounts::procs::{FakeApps, FakeProcs};
    let p = Rig::new("move-usage", true, FakeProcs::new(), FakeApps::new());
    let (_tmp, flag, _, limits) = rig();
    flag.set(true);
    let limits = Arc::new(limits);
    limits.set_codex(Arc::new(Accounts(Mutex::new("first"))), Box::new(|| false));
    p.ops.attach_limits(&limits);
    std::fs::write(p.codex_auth(), codex_login("a@example.invalid", "u1", "w1")).unwrap();
    p.http.ok(
        200,
        r#"{"rate_limit":{"primary_window":{"used_percent":42,"limit_window_seconds":18000}}}"#,
    );
    limits.record_hit(
        Tool::Codex,
        serde_json::from_value(hit(&json!("u1:w1"))).unwrap(),
        NOW,
    );
    let r = p
        .call(
            notchling_local_api::ops::PROVIDERS_USAGE,
            json!({"provider":"codex","refresh":true}),
        )
        .unwrap();
    let window = &r["reports"]["u1:w1"]["groups"][0]["bars"][0];
    assert_eq!(window["percent"], 100.0);
    assert_eq!(window["resets_at"], NOW + 16860.0);
}

#[test]
fn running_jobs_are_parsed_once_and_a_new_one_is_seen_at_once() {
    use notchling_engine::delegate::options::Options;
    use notchling_engine::delegate::record::{self, Delegation};
    use notchling_engine::delegate::record_cache;
    let (tmp, _, _, _) = rig();
    let folder = tmp.root().join(record::FOLDER);
    let started = |account: &str| {
        let options = Options {
            tool: Tool::Codex,
            prompt: "Fix it".into(),
            model: None,
            effort: None,
            folder: "work".into(),
            out: None,
            write: false,
            map: false,
            session: None,
            timeout: std::time::Duration::from_secs(60),
            commands: Vec::new(),
        };
        let pid = std::process::id();
        let mut job = Delegation::new("parent", "work", &options, NOW - 1.0, pid);
        job.session = Some(format!("job-{account}"));
        job.account = Some(account.to_string());
        record::write(&folder, &job).unwrap();
    };
    let parsed = || {
        let cache = record_cache::shared().lock().unwrap();
        cache.parsed_in(&folder)
    };
    let ops = QuotaOps::open(tmp.root().to_owned(), &tmp.path("codex"));

    started("one");
    for _ in 0..2 {
        let jobs = ops.live_jobs(Tool::Codex, NOW);
        assert_eq!(jobs, [("one".to_string(), false)]);
    }
    assert_eq!(parsed(), 1);

    started("two");
    assert_eq!(ops.live_jobs(Tool::Codex, NOW).len(), 2);
    assert_eq!(parsed(), 2);
}
