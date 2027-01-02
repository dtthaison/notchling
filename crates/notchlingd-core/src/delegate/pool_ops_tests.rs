use crate::delegate_claude_ops::{ClaudeDelegate, SETTINGS_FILE};
use crate::delegate_quota_ops::QuotaOps;
use crate::limits_ops::LIMITS_SET_MODE;
use crate::limits_ops_tests::{rig, TempDir, NOW};
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::record;
use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
use notchling_engine::limits::sources::{
    AccountInfo, ClaudeSource, LaneInfo, ProviderAccountInfo, ProviderSource,
};
use notchling_engine::limits::usage::{AccountUsage, UsageWindow};
use notchling_engine::settings::Settings;
use notchling_local_api::wire::ops::DELEGATE_QUOTA_STATUS;
use serde_json::{json, Value};
use std::sync::Arc;

struct Logins;

impl ProviderSource for Logins {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<ProviderAccountInfo> {
        [("first", true), ("second", true), ("third", false)]
            .into_iter()
            .map(|(id, switchable)| ProviderAccountInfo {
                id: id.into(),
                email: format!("{id}@example.invalid"),
                needs_login: id == "third",
                switchable,
            })
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        Some("first".into())
    }

    fn usage_report(&self, id: &str) -> Option<UsageReport> {
        let percent = if id == "first" { 61.0 } else { 12.0 };
        Some(UsageReport {
            groups: vec![Group {
                name: None,
                bars: vec![Bar {
                    projected: false,
                    label: "5h".into(),
                    kind: BarKind::Session,
                    percent,
                    resets_at: None,
                }],
            }],
            fetched: NOW,
        })
    }

    fn switch_to(&self, _: &str) -> Result<(), String> {
        panic!("a switch was made");
    }
}

fn pool(limits: &crate::limits_ops::LimitsOps) -> Vec<Value> {
    limits
        .call(DELEGATE_QUOTA_STATUS, &json!({"tool": "agy", "pool": true}))
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn the_pool_lists_every_login_and_only_the_active_one_is_reachable_without_switching() {
    let (_tmp, flag, _, limits) = rig();
    limits.set_antigravity(Arc::new(Logins), Box::new(|| true));
    assert_eq!(pool(&limits), Vec::<Value>::new());
    flag.set(true);
    limits
        .call(
            LIMITS_SET_MODE,
            &json!({"provider": "antigravity", "mode": "notify"}),
        )
        .unwrap();
    let rows = pool(&limits);
    let reach: Vec<(&str, bool, bool)> = rows
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap(),
                r["active"].as_bool().unwrap(),
                r["reachable"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        reach,
        vec![
            ("first", true, true),
            ("second", false, false),
            ("third", false, false)
        ]
    );
    assert_eq!(rows[0]["session"], 61.0);
    assert_eq!(rows[2]["signedOut"], true);
}

#[test]
fn with_switching_on_the_other_signed_in_logins_are_reachable() {
    let (_tmp, flag, _, limits) = rig();
    limits.set_antigravity(Arc::new(Logins), Box::new(|| true));
    flag.set(true);
    limits
        .call(
            LIMITS_SET_MODE,
            &json!({"provider": "antigravity", "mode": "notifyAndSwitch"}),
        )
        .unwrap();
    let rows = pool(&limits);
    let reachable: Vec<bool> = rows
        .iter()
        .map(|r| r["reachable"].as_bool().unwrap())
        .collect();
    assert_eq!(reachable, vec![true, true, false]);
    assert_eq!(rows[1]["session"], 12.0);
}

#[test]
fn a_pool_for_an_unknown_tool_is_refused() {
    let (_tmp, _, _, limits) = rig();
    assert!(limits
        .call(
            DELEGATE_QUOTA_STATUS,
            &json!({"tool": "nope", "pool": true})
        )
        .is_err());
}

struct Claudes;

impl ClaudeSource for Claudes {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<AccountInfo> {
        ["a", "b", "c"]
            .into_iter()
            .map(|id| AccountInfo {
                id: id.into(),
                email: format!("{id}@example.invalid"),
                needs_login: id == "c",
            })
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        Some("a".into())
    }

    fn usage(&self, id: &str) -> Option<AccountUsage> {
        let (session, week) = if id == "a" {
            (10.0, 70.0)
        } else {
            (30.0, 20.0)
        };
        let window = |percent| {
            Some(UsageWindow {
                percent,
                resets_at: Some(NOW + 3600.0),
            })
        };
        Some(AccountUsage {
            session: window(session),
            week: window(week),
            fetched: NOW,
            ..AccountUsage::default()
        })
    }

    fn lanes(&self) -> Vec<LaneInfo> {
        Vec::new()
    }

    fn switch_to(&self, _: &str) -> Result<(), String> {
        panic!("a switch was made");
    }

    fn switch_lane(&self, _: &str, _: &str) -> Result<(), String> {
        panic!("a lane was switched");
    }
}

#[test]
fn the_claude_pool_marks_the_accounts_turned_on_for_delegated_work() {
    let tmp = TempDir::new("pool-claude");
    let mut store = Settings::open(&tmp.path(SETTINGS_FILE)).unwrap();
    store
        .set("delegateClaudeAccounts", json!(["b", "c"]))
        .unwrap();
    let delegate = ClaudeDelegate::open(tmp.root().to_owned());
    delegate.set_source(Arc::new(Claudes));
    let rows = delegate.pool(NOW);
    let seen: Vec<(&str, bool, bool, bool, Option<f64>)> = rows
        .iter()
        .map(|a| (a.id.as_str(), a.active, a.reachable, a.signed_out, a.used()))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("b", false, true, false, Some(30.0)),
            ("c", false, false, true, Some(30.0)),
            ("a", true, false, false, Some(70.0)),
        ]
    );
    assert_eq!(Tool::Claude.raw(), "claude");
}

#[test]
fn a_job_pool_is_empty_while_claude_delegation_is_switched_off() {
    let tmp = TempDir::new("pool-job");
    let mut store = Settings::open(&tmp.path(SETTINGS_FILE)).unwrap();
    let delegate = ClaudeDelegate::open(tmp.root().to_owned());
    delegate.set_source(Arc::new(Claudes));
    assert_eq!(delegate.job_pool(NOW).len(), 3);
    let switch = notchling_engine::delegate::switches::key_of(Tool::Claude);
    store.set(switch, json!(false)).unwrap();
    assert!(delegate.job_pool(NOW).is_empty());
}

fn record_of(tool: &str, model: &str, account: &str, ended: bool, pid: u32) -> record::Delegation {
    record::Delegation {
        version: record::Delegation::VERSION,
        parent_session: "p".into(),
        parent_cwd: "/w".into(),
        tool: tool.into(),
        session: None,
        model: Some(model.into()),
        effort: None,
        description: "job".into(),
        started: NOW - 60.0,
        ended: ended.then_some(NOW - 30.0),
        outcome: None,
        pid,
        account: Some(account.into()),
        account_label: None,
        tried_accounts: Vec::new(),
        attempt_accounts: Vec::new(),
        skipped_accounts: Vec::new(),
        retried_on: None,
        timed_out: false,
        folder: None,
        write: false,
        commands: Vec::new(),
        commands_from: None,
        followup_of: None,
        followups: 0,
        last_started: None,
        reason: None,
        machine: None,
        dispatch: None,
        needs_checks: false,
        review: None,
        quiet_secs: None,
        branch: None,
        head: None,
        earlier: Default::default(),
        image: false,
        use_at_start: None,
        use_at_end: None,
        earlier_plans: Vec::new(),
    }
}

#[test]
fn live_delegated_jobs_are_counted_per_tool_and_account() {
    let tmp = TempDir::new("pool-jobs");
    let dir = tmp.path("data");
    let folder = dir.join(record::FOLDER);
    let me = std::process::id();
    for (i, (tool, model, account, ended)) in [
        ("agy", "gemini-4-carbon", "first", false),
        ("agy", "gemini-3.8-flash", "first", false),
        ("agy", "gemini-4-carbon", "first", true),
        ("agy", "claude-sonnet", "second", false),
        ("codex", "gpt-6.2-sol", "first", false),
    ]
    .into_iter()
    .enumerate()
    {
        let mut one = record_of(tool, model, account, ended, me);
        one.session = Some(format!("s{i}"));
        record::write(&folder, &one).unwrap();
    }
    let mut gone = record_of("agy", "gemini-4-carbon", "first", false, 0);
    gone.session = Some("gone".into());
    record::write(&folder, &gone).unwrap();
    let ops = QuotaOps::open(dir, &tmp.path("codex"));
    let mut live = ops.live_jobs(Tool::Agy, NOW);
    live.sort();
    assert_eq!(
        live,
        vec![
            ("first".to_string(), true),
            ("first".to_string(), true),
            ("second".to_string(), false)
        ]
    );
    assert_eq!(ops.live_jobs(Tool::Codex, NOW).len(), 1);
}

#[test]
fn a_job_on_another_machine_never_counts_against_this_macs_pool() {
    let tmp = TempDir::new("pool-remote");
    let dir = tmp.path("data");
    let folder = dir.join(record::FOLDER);
    let mut remote = record_of(
        "agy",
        "gemini-4-carbon",
        "theirs",
        false,
        std::process::id(),
    );
    remote.machine = Some("m1".into());
    remote.dispatch = Some("d-1".into());
    record::write(&folder, &remote).unwrap();
    let ops = QuotaOps::open(dir, &tmp.path("codex"));
    assert!(ops.live_jobs(Tool::Agy, NOW).is_empty());
}

fn off_flags(delegate_dir: &std::path::Path, tmp: &TempDir, list: Option<Value>) -> Vec<bool> {
    if let Some(list) = list {
        Settings::open(&delegate_dir.join(SETTINGS_FILE))
            .unwrap()
            .set("delegateAgyAccounts", list)
            .unwrap();
    }
    let ops = QuotaOps::open(delegate_dir.to_owned(), &tmp.path("codex"));
    ops.register(Tool::Agy, Arc::new(Logins));
    let flag =
        crate::switches::SwitchFlag::off(crate::switches::ACCOUNTS, crate::switches::ACCOUNTS_OFF);
    flag.set(true);
    ops.pool(
        Tool::Agy,
        &flag,
        &notchling_engine::limits::mode::LimitConfig::in_memory(),
        None,
        NOW,
    )
    .iter()
    .map(|a| a.off)
    .collect()
}

#[test]
fn accounts_not_in_the_delegation_list_are_marked_off() {
    let tmp = TempDir::new("pool-agy-list");
    let dir = tmp.path("data");
    assert_eq!(off_flags(&dir, &tmp, None), vec![false, false, false]);
    assert_eq!(
        off_flags(&dir, &tmp, Some(json!([]))),
        vec![false, false, false],
        "an empty list means every account"
    );
    assert_eq!(
        off_flags(&dir, &tmp, Some(json!(["second", "gone"]))),
        vec![true, false, true]
    );
}

#[test]
fn an_antigravity_seat_carries_each_pools_own_numbers() {
    let bar = |kind: BarKind, percent: f64| Bar {
        label: "x".into(),
        kind,
        percent,
        resets_at: None,
        projected: false,
    };
    let report = UsageReport {
        groups: vec![
            Group {
                name: Some("Gemini Models".into()),
                bars: vec![bar(BarKind::Session, 92.0), bar(BarKind::Week, 30.0)],
            },
            Group {
                name: Some("Claude and GPT models".into()),
                bars: vec![bar(BarKind::Week, 12.0)],
            },
        ],
        fetched: NOW,
    };
    let pools = crate::delegate_pool_ops::pools_of("a", &report, false);
    let got: Vec<(&str, Option<f64>, Option<f64>)> = pools
        .iter()
        .map(|p| (p.name.as_str(), p.session, p.week))
        .collect();
    assert_eq!(
        got,
        vec![
            ("Gemini Models", Some(92.0), Some(30.0)),
            ("Claude and GPT models", None, Some(12.0)),
        ]
    );
    let one = UsageReport {
        groups: report.groups[..1].to_vec(),
        fetched: NOW,
    };
    assert!(crate::delegate_pool_ops::pools_of("a", &one, false).is_empty());
}

#[test]
fn delegate_agy_account_ranks_every_login_and_claims_an_inactive_one() {
    use crate::delegate_agy_ops::tests::FakeClaims;
    use crate::delegate_agy_ops::AgyClaims;
    use notchling_local_api::wire::ops::{DELEGATE_AGY_ACCOUNT, DELEGATE_AGY_DONE};
    let (_tmp, flag, _, limits) = rig();
    limits.set_antigravity(Arc::new(Logins), Box::new(|| true));
    let claims = Arc::new(FakeClaims::default());
    limits.set_agy_claims(claims.clone());
    flag.set(true);
    limits
        .call(
            LIMITS_SET_MODE,
            &json!({"provider": "antigravity", "mode": "notify"}),
        )
        .unwrap();
    let reply = limits
        .call(DELEGATE_AGY_ACCOUNT, &json!({"account": "auto"}))
        .unwrap();
    assert_eq!(reply["id"], "second");
    assert_eq!(reply["email"], "second@example.com");
    assert_eq!(claims.claimed(), vec!["second".to_string()]);
    let signed_out = limits
        .call(
            DELEGATE_AGY_ACCOUNT,
            &json!({"account": "third@example.invalid"}),
        )
        .unwrap();
    assert_eq!(signed_out["refused"]["code"], "signed_out");
    let done = limits
        .call(
            DELEGATE_AGY_DONE,
            &json!({"id": "second", "claim": reply["claim"]}),
        )
        .unwrap();
    assert_eq!(done["ok"], true);
}

#[test]
fn the_new_choice_is_asked_for_an_antigravity_login_only_when_the_job_says_so() {
    use crate::delegate_agy_ops::tests::FakeClaims;
    use notchling_local_api::wire::ops::DELEGATE_AGY_ACCOUNT;
    let (_tmp, limits) = agy_rig(json!([]));
    limits.set_agy_claims(Arc::new(FakeClaims::default()));
    let since = json!(NOW - 60.0);
    let asked = |choice: &str| {
        let args = json!({
            "account": "first@example.invalid", "choice": choice, "chat": "agy",
            "model": "gemini-4-hydrogen", "waiting_since": since,
        });
        let mine = limits.call(DELEGATE_AGY_ACCOUNT, &args).unwrap();
        (mine, as_agent(&limits, DELEGATE_AGY_ACCOUNT, args))
    };
    let (mine, agents) = asked("new");
    for reply in [&mine, &agents] {
        assert_eq!(reply["refused"]["code"], "limit_reached", "{reply}");
        let told = reply["refused"]["waitingSince"].as_f64();
        assert_eq!(told, Some((NOW - 60.0).trunc()), "{reply}");
    }
    no_address(&agents);
    let (mine, agents) = asked("");
    assert_eq!(
        (&mine["active"], &agents["active"]),
        (&json!(true), &json!(true))
    );
}

fn as_agent(limits: &crate::limits_ops::LimitsOps, op: &str, args: Value) -> Value {
    use notchling_local_api::{bind_identity, AgentIdentity, Caller, ClientKind, Tier};
    let _bound = bind_identity(Some(AgentIdentity {
        verified: true,
        ..AgentIdentity::shell()
    }));
    let caller = Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: None,
    };
    crate::op_group::OpGroup::call(limits, &caller, op, &args).unwrap()
}

fn agy_rig(on: Value) -> (TempDir, crate::limits_ops::LimitsOps) {
    let (tmp, flag, _, limits) = rig();
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let mut store = Settings::open(&data.join(SETTINGS_FILE)).unwrap();
    store.set("delegateAgyAccounts", on).unwrap();
    let limits = limits.with_quota_in(&data);
    limits.set_antigravity(Arc::new(Logins), Box::new(|| true));
    flag.set(true);
    limits
        .call(
            LIMITS_SET_MODE,
            &json!({"provider": "antigravity", "mode": "notifyAndSwitch"}),
        )
        .unwrap();
    (tmp, limits)
}

fn no_address(reply: &Value) {
    let text = reply.to_string();
    assert!(!text.contains("@example."), "{text}");
}

#[test]
fn an_agent_sees_only_the_antigravity_logins_that_are_on_and_masked() {
    let (_tmp, limits) = agy_rig(json!(["second"]));
    let full = pool(&limits);
    assert_eq!(full.len(), 3);
    assert_eq!(full[1]["label"], "second@example.invalid");
    let reply = as_agent(
        &limits,
        DELEGATE_QUOTA_STATUS,
        json!({"tool": "agy", "pool": true}),
    );
    no_address(&reply);
    let rows = reply.as_array().unwrap();
    assert_eq!(rows.len(), 2, "{reply}");
    assert_eq!(rows[0]["id"], full[1]["id"]);
    assert_eq!(rows[0]["label"], "s***@e***.invalid");
    assert_eq!(rows[1]["id"], "unnamed");
    assert_eq!(rows[1]["active"], true);
    let status = as_agent(&limits, DELEGATE_QUOTA_STATUS, json!({"tool": "agy"}));
    assert_eq!(status, json!({"account": "unnamed", "hits": []}));
}

#[test]
fn an_agent_claims_an_antigravity_login_by_its_opaque_id() {
    use crate::delegate_agy_ops::tests::FakeClaims;
    use crate::delegate_agy_ops::AgyClaims;
    use notchling_local_api::wire::ops::{DELEGATE_AGY_ACCOUNT, DELEGATE_AGY_DONE};
    let (_tmp, limits) = agy_rig(json!(["second"]));
    let claims = Arc::new(FakeClaims::default());
    limits.set_agy_claims(claims.clone());
    let id = pool(&limits)[1]["id"].as_str().unwrap().to_string();
    assert!(id.starts_with("acct-"), "{id}");
    for account in [id.as_str(), "second@example.invalid", "auto"] {
        let reply = as_agent(&limits, DELEGATE_AGY_ACCOUNT, json!({"account": account}));
        no_address(&reply);
        assert_eq!(reply["id"], json!(id));
        assert_eq!(reply["email"], "s***@e***.invalid");
        assert_eq!(claims.claimed(), vec!["second".to_string()]);
        let done = as_agent(
            &limits,
            DELEGATE_AGY_DONE,
            json!({"id": id, "claim": reply["claim"]}),
        );
        assert_eq!(done["ok"], true);
        assert!(claims.claimed().is_empty());
    }
    let refusal = |name: &str| {
        let reply = as_agent(&limits, DELEGATE_AGY_ACCOUNT, json!({"account": name}));
        reply.to_string().replace(name, "X")
    };
    assert_eq!(
        refusal("first@example.invalid"),
        refusal("nobody@example.invalid")
    );
}

#[test]
fn an_agent_sees_only_the_claude_accounts_that_are_on_and_masked() {
    let (tmp, _, _, limits) = rig();
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let mut store = Settings::open(&data.join(SETTINGS_FILE)).unwrap();
    store.set("delegateClaudeAccounts", json!(["b"])).unwrap();
    let limits = limits.with_delegate_in(&data).with_quota_in(&data);
    limits.set_claude_delegate(Arc::new(Claudes));
    let ask = json!({"tool": "claude", "pool": true});
    let full = limits.call(DELEGATE_QUOTA_STATUS, &ask).unwrap();
    assert_eq!(full.as_array().unwrap().len(), 3);
    assert_eq!(full[0]["id"], "b");
    let reply = as_agent(&limits, DELEGATE_QUOTA_STATUS, ask);
    let rows = reply.as_array().unwrap();
    assert_eq!(rows.len(), 2, "{reply}");
    let id = rows[0]["id"].as_str().unwrap();
    assert!(id.starts_with("acct-"), "{id}");
    assert_ne!(rows[0]["label"], full[0]["label"]);
    assert_eq!(rows[1]["id"], "unnamed");
    let address = full[0]["label"].as_str().unwrap();
    assert_eq!(limits.claude_named(address).as_deref(), Some(id));
    assert_eq!(limits.claude_named("b").as_deref(), Some(id));
    assert_eq!(limits.claude_named("a"), None);
}

#[test]
fn a_seat_carries_its_weekly_reset_apart_from_the_next_reset() {
    let bar = |label: &str, kind: BarKind, percent: f64, after: f64| Bar {
        label: label.into(),
        kind,
        percent,
        resets_at: Some(NOW + after),
        projected: false,
    };
    let group = |name: &str, session: f64, week: f64| Group {
        name: Some(name.into()),
        bars: vec![
            bar("5h", BarKind::Session, 10.0, session),
            bar("Week", BarKind::Week, 10.0, week),
            bar("Opus", BarKind::Week, 40.0, 40_000.0),
        ],
    };
    let report = UsageReport {
        groups: vec![
            group("Gemini Models", 3600.0, 500_000.0),
            group("Claude and GPT models", 7200.0, 90_000.0),
        ],
        fetched: NOW,
    };
    let seat = crate::delegate_pool_ops::account(crate::delegate_pool_ops::Row {
        id: "a".into(),
        label: "a",
        active: false,
        reachable: true,
        signed_out: false,
        report: Some(&report),
        hits: Vec::new(),
        jobs: 0,
        gemini_jobs: 0,
    });
    assert_eq!(seat.read_at, Some(NOW), "when the provider was asked");
    assert_eq!(seat.resets_at, Some(NOW + 3600.0));
    assert_eq!(seat.session_resets_at, Some(NOW + 3600.0));
    let sessions: Vec<Option<f64>> = seat.pools.iter().map(|p| p.session_resets_at).collect();
    assert_eq!(sessions, vec![Some(NOW + 3600.0), Some(NOW + 7200.0)]);
    assert_eq!(seat.week_resets_at, Some(NOW + 500_000.0));
    assert_eq!(seat.week, Some(10.0));
    assert_eq!(seat.week_for("claude-opus-5-6"), Some(40.0));
    let weekly: Vec<Option<f64>> = seat.pools.iter().map(|p| p.week_resets_at).collect();
    assert_eq!(weekly, vec![Some(NOW + 500_000.0), Some(NOW + 90_000.0)]);
}

fn bar(label: &str, kind: BarKind, percent: f64, resets_at: f64) -> Bar {
    Bar {
        projected: false,
        label: label.into(),
        kind,
        percent,
        resets_at: Some(resets_at),
    }
}

fn row_of(groups: Vec<Group>) -> notchling_engine::delegate::pool::PoolAccount {
    let report = UsageReport {
        groups,
        fetched: NOW,
    };
    super::account(super::Row {
        id: "one".into(),
        label: "one@example.invalid",
        active: false,
        reachable: true,
        signed_out: false,
        report: Some(&report),
        hits: Vec::new(),
        jobs: 0,
        gemini_jobs: 0,
    })
}

#[test]
fn a_models_own_week_is_not_the_week_of_the_whole_account() {
    let row = row_of(vec![Group {
        name: None,
        bars: vec![
            bar("Week", BarKind::Week, 30.0, NOW + 600.0),
            bar("Opus", BarKind::Week, 90.0, NOW + 60.0),
        ],
    }]);
    assert_eq!(row.week, Some(30.0));
    assert_eq!(row.week_resets_at, Some(NOW + 600.0));
}

#[test]
fn a_week_that_is_not_one_models_still_counts_for_every_job() {
    let row = row_of(vec![Group {
        name: None,
        bars: vec![
            bar("Week", BarKind::Week, 30.0, NOW + 600.0),
            bar("Claude Code", BarKind::Week, 90.0, NOW + 60.0),
        ],
    }]);
    assert_eq!(row.week, Some(90.0));
}

#[test]
fn the_week_of_a_second_group_does_not_date_the_whole_seat() {
    let week = |name: &str, resets_at: f64| Group {
        name: Some(name.into()),
        bars: vec![bar("Week", BarKind::Week, 20.0, resets_at)],
    };
    let row = row_of(vec![
        week("Codex", NOW + 600.0),
        week("Code Review", NOW + 60.0),
    ]);
    assert_eq!(row.week_resets_at, Some(NOW + 600.0));
}
