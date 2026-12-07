use super::*;
use crate::acting_ops_tests::FakeRoom;
use crate::inbox_ops_tests::item;
use crate::limits_ops_tests::{rig as limits_rig, Claude, NoJobs, TempDir, NOW};
use crate::switches::{SwitchFlag, ACCOUNTS, ACCOUNTS_OFF};
use notchling_engine::accounts::claude::{ClaudeEnv, LIVE_SERVICE};
use notchling_engine::accounts::fake::{MemoryKeychain, ScriptedHttp};
use notchling_engine::accounts::http::PROFILE_URL;
use notchling_engine::accounts::keychain::Keys;
use notchling_engine::lanes::LaneStore;
use notchling_engine::limits::mode::{LimitMode, CLAUDE};
use notchling_engine::limits::usage::{parse_usage, AccountUsage};
use notchling_engine::providers::{
    AccountError, AccountProvider, AddProgress, AddStarted, Capabilities, ProviderAccount,
    ProviderRegistry, ProviderState,
};
use notchling_engine::sessions::Lane;
use notchling_local_api::{bind_identity, ClientKind};

fn caller() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: Some(1),
    }
}

fn who(verified: bool, session: &str, org: Option<&str>) -> AgentIdentity {
    let mut who = AgentIdentity::shell();
    who.verified = verified;
    who.session = verified.then(|| session.to_string());
    who.organization = org.map(str::to_string);
    who
}

struct Planted {
    id: &'static str,
    state: ProviderState,
}

impl AccountProvider for Planted {
    fn id(&self) -> ProviderId {
        ProviderId::new(self.id)
    }
    fn title(&self) -> &'static str {
        "Planted"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::ADD_ACCOUNT
    }
    fn state(&self) -> ProviderState {
        self.state.clone()
    }
    fn sync(&self, _force: bool) {}
    fn switch_to(&self, _id: &str) -> Result<(), AccountError> {
        Ok(())
    }
    fn begin_add(&self) -> Result<AddStarted, AccountError> {
        Ok(AddStarted::default())
    }
    fn poll_add(&self) -> AddProgress {
        AddProgress::Idle
    }
    fn cancel_add(&self) {}
    fn remove(&self, _id: &str) {}
    fn switch_failure_title(&self) -> &'static str {
        "Couldn't switch"
    }
}

fn planted_registry() -> ProviderRegistry {
    let mut registry = ProviderRegistry::new();
    let codex = ProviderState {
        accounts: vec![ProviderAccount::new(
            "cdx-far",
            "carol@far-secret.com",
            None,
        )],
        active_id: Some("cdx-far".into()),
        sign_in_url: Some("https://login.example/TOKEN-SECRET".into()),
        ..ProviderState::default()
    };
    registry.register(Arc::new(Planted {
        id: ProviderId::CODEX,
        state: codex,
    }));
    registry
}

struct Rig {
    _tmp: TempDir,
    _limits_tmp: TempDir,
    work: String,
    work_dir: String,
    other_dir: String,
    ops: ReadsOps,
    claude: Arc<ClaudeAccounts>,
    chain: Arc<MemoryKeychain>,
    http: Arc<ScriptedHttp>,
    home: std::path::PathBuf,
    data: std::path::PathBuf,
}

fn claude_store(
    data: &std::path::Path,
    home: &std::path::Path,
    chain: Arc<MemoryKeychain>,
    http: Arc<ScriptedHttp>,
) -> Arc<ClaudeAccounts> {
    Arc::new(ClaudeAccounts::new(ClaudeEnv {
        keys: Keys {
            runner: chain.clone(),
            user: "me".into(),
        },
        undo_keys: Keys {
            runner: chain,
            user: "me".into(),
        },
        http,
        now_ms: Arc::new(|| 1_800_000_000_000),
        config_file: home.join(".claude.json"),
        data_dir: data.to_path_buf(),
        list_file: data.join("daemon/accounts.json"),
        lanes: LaneStore::new(home, data),
        events: Arc::new(notchling_events::MemorySink::new()),
        history: Arc::new(notchling_engine::cost::account_log::NoSwitches),
    }))
}

fn rig(tag: &str) -> Rig {
    rig_with(tag, ProviderRegistry::new())
}

fn rig_with(tag: &str, registry: ProviderRegistry) -> Rig {
    rig_seen(tag, registry, None)
}

fn rig_seen(tag: &str, registry: ProviderRegistry, claude_at: Option<f64>) -> Rig {
    rig_usage(
        tag,
        registry,
        claude_at.map(|percent| {
            parse_usage(
                &json!({"five_hour": {"utilization": percent}, "seven_day": {"utilization": 5.0}}),
                NOW,
            )
        }),
    )
}

fn rig_usage(tag: &str, registry: ProviderRegistry, usage: Option<AccountUsage>) -> Rig {
    let (limits_tmp, flag, room, limits) = limits_rig();
    if let Some(usage) = usage {
        let mut claude = Claude::default();
        claude.active = Some("a1a1:0101");
        claude.active_usage = Some(usage);
        let claude = Arc::new(claude);
        limits
            .config()
            .set_mode(&CLAUDE, LimitMode::Notify)
            .unwrap();
        limits.set_claude(claude, Arc::new(NoJobs));
        flag.set(true);
        assert!(limits.tick_at(NOW));
    }
    let tmp = TempDir::new(tag);
    let home = tmp.path("home");
    let work_dir = home.join("work");
    let other_dir = home.join("other");
    std::fs::create_dir_all(work_dir.join("x")).unwrap();
    std::fs::create_dir_all(other_dir.join("y")).unwrap();
    let data = tmp.path("data");
    std::fs::create_dir_all(&data).unwrap();
    let orgs = Organizations::new(&data).with_home(&home);
    let work = orgs.create("Work", None, None).unwrap();
    orgs.set_folders(&work, &[work_dir.display().to_string()])
        .unwrap();
    let sessions = Arc::new(Mutex::new(json!([
        {"id": "s1", "cwd": work_dir.join("x").display().to_string()},
        {"id": "s3", "cwd": work_dir.join("x").display().to_string()},
        {"id": "s2", "cwd": other_dir.join("y").display().to_string()},
    ])));
    let inbox = InboxOps::new(tmp.path("inbox"), Arc::new(FakeRoom::default()));
    for (id, session, title, detail) in [
        ("own", "s1", "OWN-TITLE", "OWN-DETAIL"),
        ("mate", "s3", "MATE-TITLE", "MATE-DETAIL-SECRET"),
        ("far", "s2", "FAR-TITLE-SECRET", "FAR-DETAIL-SECRET"),
    ] {
        let mut it = item(id);
        it.title = title.into();
        it.detail = detail.into();
        it.source.session = Some(session.into());
        if id == "own" {
            it.outcome = Some(notchling_engine::inbox::outcome(
                notchling_engine::inbox::OutcomeState::Failed,
                Some("It is busy."),
                7,
            ));
            it.place = Some(notchling_engine::inbox::Place {
                branch: Some("fix/x".into()),
                ..Default::default()
            });
        }
        let raised = inbox.raise(it, None);
        if id == "own" {
            inbox.set_live(
                &raised,
                Some(notchling_engine::inbox::Live {
                    waiting_since: 5,
                    waiter: notchling_engine::inbox::Waiter::Cli,
                }),
            );
        }
    }
    let providers = Arc::new(ProvidersOps::new(
        SwitchFlag::off(ACCOUNTS, ACCOUNTS_OFF),
        registry,
        room,
    ));
    let chain = Arc::new(MemoryKeychain::new());
    let http = Arc::new(ScriptedHttp::new());
    let claude = claude_store(&data, &home, chain.clone(), http.clone());
    let ops = ReadsOps::new(
        orgs,
        &home,
        sessions,
        inbox,
        providers,
        claude.clone(),
        Arc::new(limits),
        &tmp.path("daemon"),
        Arc::new(|| NOW),
    );
    let (work_dir, other_dir) = (
        work_dir.display().to_string(),
        other_dir.display().to_string(),
    );
    Rig {
        _tmp: tmp,
        _limits_tmp: limits_tmp,
        work,
        work_dir,
        other_dir,
        ops,
        claude,
        chain,
        http,
        home,
        data,
    }
}

fn read(rig: &Rig, op: &str, args: Value) -> Value {
    rig.ops.call(&caller(), op, &args).unwrap()
}

#[test]
fn an_email_is_masked_to_its_first_letters() {
    assert_eq!(mask_email("alice@example.com"), "a***@e***.com");
    assert_eq!(mask_email("not an email"), "");
}

#[test]
fn search_keeps_only_the_callers_organization_and_drops_unplaced_rows() {
    let mut reply = json!({
        "pages": [{"title": "mine", "folder": "/a/x"}, {"title": "theirs", "folder": "/b/y"}, {"title": "none"}],
        "sessions": [{"title": "mine", "folder": "/a/x", "modified": 10.0}, {"title": "theirs", "folder": "/b/y", "modified": 10.0}],
    });
    let org_of = |f: &str| if f.starts_with("/a") { "work" } else { "other" }.to_string();
    scope_search(&mut reply, Some("work"), &json!({}), &org_of);
    assert_eq!(reply["pages"].as_array().unwrap().len(), 1);
    assert_eq!(reply["sessions"].as_array().unwrap().len(), 1);
    assert!(!reply.to_string().contains("theirs"));
}

#[test]
fn search_for_a_caller_with_no_session_is_empty_with_the_reason() {
    let mut reply = json!({"pages": [{"folder": "/a/x"}], "sessions": [{"folder": "/a/x"}]});
    scope_search(&mut reply, None, &json!({}), &|_| "personal".to_string());
    assert_eq!(reply["pages"], json!([]));
    assert_eq!(reply["sessions"], json!([]));
    assert_eq!(reply["reason"], json!("no_session"));
}

#[test]
fn search_kind_and_since_narrow_the_answer() {
    let mut reply = json!({
        "pages": [{"folder": "/a"}],
        "sessions": [{"folder": "/a", "modified": 5.0}, {"folder": "/a", "modified": 50.0}],
    });
    scope_search(
        &mut reply,
        Some("o"),
        &json!({"kind": "sessions", "since": 10.0}),
        &|_| "o".into(),
    );
    assert_eq!(reply["pages"], json!([]));
    assert_eq!(reply["sessions"].as_array().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn a_shell_or_unverified_caller_gets_nothing_and_no_personal_data() {
    let rig = rig("shell");
    for identity in [
        None,
        Some(who(false, "s1", None)),
        Some(who(false, "s1", Some("personal"))),
        Some(who(true, "s1", None)),
    ] {
        let _bound = bind_identity(identity);
        for op in READ_OPS {
            let reply = read(&rig, op, json!({}));
            assert_eq!(reply["reason"], json!("no_session"), "{op}");
            let text = reply.to_string();
            for planted in ["OWN-", "MATE-", "FAR-", "personal"] {
                assert!(!text.contains(planted), "{op} leaked {planted}");
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn a_verified_session_sees_its_own_items_in_full_and_its_organization_by_title() {
    let rig = rig("inbox");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::INBOX_MINE, json!({}));
    assert_eq!(reply["own"].as_array().unwrap().len(), 1);
    assert_eq!(reply["own"][0]["detail"], json!("OWN-DETAIL"));
    assert_eq!(reply["own"][0]["outcome"]["state"], json!("failed"));
    assert_eq!(reply["own"][0]["outcome"]["reason"], json!("It is busy."));
    assert_eq!(reply["own"][0]["outcome"]["atMs"], json!(7));
    assert_eq!(reply["own"][0]["place"]["branch"], json!("fix/x"));
    assert_eq!(reply["own"][0]["blocking"], json!(true));
    assert_eq!(reply["own"][0]["waitingSince"], json!(5));
    assert_eq!(reply["own"][0]["waiter"], json!("cli"));
    assert!(reply["organization"][0].get("blocking").is_none());
    assert!(reply["organization"][0].get("outcome").is_none());
    assert_eq!(reply["organization"].as_array().unwrap().len(), 1);
    assert_eq!(reply["organization"][0]["title"], json!("MATE-TITLE"));
    assert_eq!(reply["otherOrganizations"], json!(1));
    let text = reply.to_string();
    assert!(!text.contains("MATE-DETAIL"));
    assert!(!text.contains("FAR-"));
}

#[cfg(unix)]
#[test]
fn another_organizations_session_sees_none_of_the_first_ones_text() {
    let rig = rig("inbox-other");
    let _bound = bind_identity(Some(who(true, "s2", Some("personal"))));
    let reply = read(&rig, ops::INBOX_MINE, json!({}));
    assert_eq!(reply["own"][0]["detail"], json!("FAR-DETAIL-SECRET"));
    let text = reply.to_string();
    for planted in ["OWN-", "MATE-"] {
        assert!(!text.contains(planted), "leaked {planted}");
    }
    assert_eq!(reply["otherOrganizations"], json!(2));
}

#[cfg(unix)]
#[test]
fn a_session_a_running_job_resumed_in_another_organization_is_not_shown_to_the_first() {
    let rig = rig("inbox-resumed");
    let job = json!({
        "id": "job-3", "resumeSessionId": "s3", "cwd": format!("{}/y", rig.other_dir),
        "target": {"job": "j3"}, "group": "working", "label": "Working",
    });
    if let Some(rows) = rig.ops.sessions.lock().unwrap().as_array_mut() {
        rows.push(job);
    }
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::INBOX_MINE, json!({}));
    assert_eq!(reply["organization"], json!([]));
    assert_eq!(reply["otherOrganizations"], json!(2));
    assert!(!reply.to_string().contains("MATE-"));
}

#[cfg(unix)]
#[test]
fn organizations_mine_names_only_the_callers_and_counts_the_rest() {
    let rig = rig("orgs");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::ORGANIZATIONS_MINE, json!({}));
    assert_eq!(reply["organization"]["name"], json!("Work"));
    assert_eq!(reply["others"], json!(1));
    assert!(!reply.to_string().contains("Personal"));
}

#[cfg(unix)]
#[test]
fn accounts_and_limits_answer_for_a_verified_session() {
    let rig = rig("acc");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::ACCOUNTS_SUMMARY, json!({}));
    assert_eq!(reply["organization"], json!(rig.work));
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "codex"}));
    assert!(reply["tool"].get("usable").is_some());
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "nope"}));
    assert_eq!(reply["tool"]["reason"], json!("unknown_tool"));
    let known = reply["tool"]["tools"].as_array().unwrap();
    assert!(known.contains(&json!("codex")), "{known:?}");
}

const PLANTED_OF_WORK: [&str; 8] = [
    "alice@work-corp.com",
    "erin@work-corp.com",
    "email:",
    "work-corp",
    "acc-work",
    "OWN-",
    "MATE-",
    "TOKEN-SECRET",
];

const PLANTED_OF_FAR: [&str; 8] = [
    "bob@far-secret.com",
    "carol@far-secret.com",
    "far-secret",
    "acc-far",
    "cdx-far",
    "FAR-",
    "TOKEN-SECRET",
    "bob@",
];

fn assign_work(rig: &Rig) {
    let data = rig._tmp.path("data");
    notchling_engine::store::put_doc(
        &data,
        Kind::Claude.doc(),
        r#"[
            {"id":"acc-work","email":"alice@work-corp.com","plan":"max"},
            {"id":"acc-far","email":"bob@far-secret.com","plan":"pro"},
            {"id":"email:erin@work-corp.com","email":"erin@work-corp.com","plan":"pro"}
        ]"#,
    )
    .unwrap();
    Organizations::new(&data)
        .with_home(&rig._tmp.path("home"))
        .set_organization(Kind::Claude, "acc-work", &rig.work)
        .unwrap();
    Organizations::new(&data)
        .with_home(&rig._tmp.path("home"))
        .set_organization(Kind::Claude, "email:erin@work-corp.com", &rig.work)
        .unwrap();
}

fn every_read(rig: &Rig) -> Vec<(&'static str, String)> {
    let mut all = Vec::new();
    for op in READ_OPS {
        all.push((op, read(rig, op, json!({})).to_string()));
    }
    for tool in ["claude", "codex", "agy"] {
        all.push((
            "limits.summary",
            read(rig, ops::LIMITS_SUMMARY, json!({"tool": tool, "pool": "x"})).to_string(),
        ));
    }
    all
}

#[cfg(unix)]
#[test]
fn a_planted_email_token_folder_and_inbox_text_of_another_organization_appear_in_no_reply() {
    let rig = rig_with("planted-far", planted_registry());
    assign_work(&rig);
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let mut seen_account = false;
    for (op, text) in every_read(&rig) {
        for planted in PLANTED_OF_FAR {
            assert!(!text.contains(planted), "{op} leaked {planted}: {text}");
        }
        assert!(
            !text.contains(&rig.other_dir),
            "{op} leaked a folder: {text}"
        );
        seen_account |= text.contains("a***@w***.com");
    }
    assert!(seen_account, "the caller's own masked account is shown");
}

#[cfg(unix)]
#[test]
fn a_planted_email_token_folder_and_inbox_text_of_the_first_organization_appear_in_no_other_reply()
{
    let rig = rig_with("planted-work", planted_registry());
    assign_work(&rig);
    let _bound = bind_identity(Some(who(true, "s2", Some("personal"))));
    for (op, text) in every_read(&rig) {
        for planted in PLANTED_OF_WORK {
            assert!(!text.contains(planted), "{op} leaked {planted}: {text}");
        }
        assert!(
            !text.contains(&rig.work_dir),
            "{op} leaked a folder: {text}"
        );
        assert!(
            !text.contains("Work"),
            "{op} leaked the organization name: {text}"
        );
    }
}

#[cfg(unix)]
#[test]
fn another_sessions_inbox_text_in_the_same_organization_is_a_title_only() {
    let rig = rig("inbox-mate");
    let _bound = bind_identity(Some(who(true, "s3", Some(&rig.work))));
    let text = read(&rig, ops::INBOX_MINE, json!({})).to_string();
    assert!(text.contains("MATE-DETAIL-SECRET"));
    assert!(!text.contains("OWN-DETAIL"), "{text}");
    assert!(text.contains("OWN-TITLE"));
}

#[cfg(unix)]
#[test]
fn a_planted_search_row_of_another_organization_or_for_a_shell_is_dropped() {
    let rig = rig("search-planted");
    let reply = || {
        json!({
            "pages": [
                {"title": "mine page", "folder": format!("{}/x", rig.work_dir)},
                {"title": "far page bob@far-secret.com TOKEN-SECRET", "folder": format!("{}/y", rig.other_dir)},
            ],
            "sessions": [
                {"title": "mine", "folder": format!("{}/x", rig.work_dir), "modified": 1.0},
                {"title": "far session FAR-DETAIL-SECRET", "folder": format!("{}/y", rig.other_dir), "modified": 1.0},
            ],
        })
    };
    let org_of = |f: &str| rig.ops.folder_org(f);
    let bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let mut mine = reply();
    let org = rig.ops.search_org(&caller());
    assert_eq!(org.as_deref(), Some(rig.work.as_str()));
    scope_search(&mut mine, org.as_deref(), &json!({}), &org_of);
    let text = mine.to_string();
    assert!(text.contains("mine page"));
    for planted in ["far-secret", "TOKEN-SECRET", "FAR-"] {
        assert!(!text.contains(planted), "{planted}");
    }
    drop(bound);
    for identity in [None, Some(who(false, "s1", Some(&rig.work)))] {
        let _bound = bind_identity(identity);
        let mut shell = reply();
        let org = rig.ops.search_org(&caller());
        assert_eq!(org, None);
        scope_search(&mut shell, org.as_deref(), &json!({}), &org_of);
        assert_eq!(shell["reason"], json!("no_session"));
        let text = shell.to_string();
        for planted in ["mine page", "far-secret", "personal"] {
            assert!(!text.contains(planted), "{planted}");
        }
    }
}

#[cfg(unix)]
#[test]
fn a_shell_with_planted_accounts_still_gets_nothing_from_any_read() {
    let rig = rig_with("planted-shell", planted_registry());
    for identity in [None, Some(who(false, "s1", Some("personal")))] {
        let _bound = bind_identity(identity);
        for (op, text) in every_read(&rig) {
            assert!(text.contains("no_session"), "{op}: {text}");
            for planted in PLANTED_OF_FAR.iter().chain(PLANTED_OF_WORK.iter()) {
                assert!(!text.contains(planted), "{op} leaked {planted}: {text}");
            }
            assert!(!text.contains("personal"), "{op}: {text}");
        }
    }
}

fn claude_limits(rig: &Rig) -> Value {
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    read(rig, ops::LIMITS_SUMMARY, json!({"tool": "claude"}))["tool"].clone()
}

#[cfg(unix)]
#[test]
fn claude_limits_reads_the_active_account_from_the_store() {
    let rig = rig("claude-limits-store");
    plant_claude(&rig);
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "claude"}));
    assert_eq!(reply["tool"]["reason"], Value::Null, "{reply}");
    assert_eq!(reply["tool"]["usable"], json!(true), "{reply}");
}

#[cfg(unix)]
#[test]
fn claude_limits_hides_the_active_account_from_other_organizations() {
    let rig = rig("claude-limits-other");
    plant_claude(&rig);
    let _bound = bind_identity(Some(who(true, "s2", Some(PERSONAL_ID))));
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "claude"}));
    assert_eq!(
        reply["tool"]["reason"],
        json!("other_organization"),
        "{reply}"
    );
    assert_eq!(reply["tool"]["usable"], Value::Null, "{reply}");
}

#[cfg(unix)]
#[test]
fn claude_uses_the_reading_of_the_active_account_only() {
    let rig = rig_seen("claude-same", ProviderRegistry::new(), Some(99.0));
    plant_claude(&rig);
    let tool = claude_limits(&rig);
    assert_eq!(tool["usable"], json!(false), "{tool}");
    assert_eq!(tool["reason"], json!("pool_full"), "{tool}");

    set_live_claude(&rig, "a2a2", "0202", "bob@work-corp.com");
    let tool = claude_limits(&rig);
    assert_eq!(
        tool["usable"],
        json!(true),
        "the old account's windows: {tool}"
    );
    assert_eq!(tool["pools"], json!([]), "{tool}");
}

#[cfg(unix)]
#[test]
fn claude_reports_the_worst_window_and_only_shows_raw_keys_when_asked() {
    let usage = parse_usage(
        &json!({
            "five_hour": {"utilization": 80.0},
            "seven_day": {"utilization": 91.0},
            "seven_day_fable": {"utilization": 97.0, "resets_at": "2027-02-01T00:00:00Z", "token": "ignored"},
            "seven_day_opus": null,
            "limits": [{"kind": "model_week", "percent": 67.0, "scope": {"model": {"display_name": "Sonnet"}}, "token": "ignored"}],
            "token": "ignored"
        }),
        NOW,
    );
    let resets_at = usage
        .models
        .iter()
        .find(|m| m.name == "Fable")
        .unwrap()
        .window
        .resets_at
        .unwrap();
    let rig = rig_usage("claude-raw", ProviderRegistry::new(), Some(usage));
    plant_claude(&rig);
    let tool = claude_limits(&rig);
    assert_eq!(tool["usable"], true);
    assert_eq!(
        tool["pools"][0]["worst"],
        json!({"label": "Fable", "percent": 97.0, "resetsAt": resets_at})
    );
    assert!(tool.get("raw").is_none());

    let args = json!({"tool": "claude", "raw": true});
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::LIMITS_SUMMARY, args.clone());
    assert_eq!(
        reply["tool"]["raw"],
        json!([
            {"key": "five_hour", "percent": 80.0, "resetsAt": null},
            {"key": "seven_day", "percent": 91.0, "resetsAt": null},
            {"key": "seven_day_fable", "percent": 97.0, "resetsAt": resets_at},
            {"key": "seven_day_opus", "percent": null, "resetsAt": null},
            {"key": "limits[0]", "kind": "model_week", "model": "Sonnet", "percent": 67.0}
        ])
    );
    assert_eq!(reply["tool"]["raw"], reply["tools"]["claude"]["raw"]);
    assert!(!reply.to_string().contains("\"token\""));
    let _other = bind_identity(Some(who(true, "s2", Some(PERSONAL_ID))));
    let reply = read(&rig, ops::LIMITS_SUMMARY, args);
    assert_eq!(reply["tool"]["reason"], "other_organization");
    assert!(reply["tool"].get("raw").is_none());
}

#[test]
fn a_pool_without_windows_has_no_worst_field() {
    let ready = quota::readiness_of_windows(Some(NOW), true, vec![], NOW);
    let reply = ready_value(&ready);
    assert_eq!(reply["pools"][0]["windows"], json!([]));
    assert!(reply["pools"][0].get("worst").is_none());
}

#[cfg(unix)]
#[test]
fn a_signed_out_claude_account_is_not_usable_with_or_without_a_reading() {
    for (tag, seen) in [("claude-out-seen", Some(10.0)), ("claude-out-none", None)] {
        let rig = rig_seen(tag, ProviderRegistry::new(), seen);
        plant_claude(&rig);
        let mut accounts = rig.claude.snapshot().accounts;
        accounts[0].needs_login = true;
        notchling_engine::store::put_doc(
            &rig.data,
            Kind::Claude.doc(),
            &serde_json::to_string(&accounts).unwrap(),
        )
        .unwrap();
        let tool = claude_limits(&rig);
        assert_eq!(tool["usable"], json!(false), "{tag}: {tool}");
        assert_eq!(tool["reason"], json!("signed_out"), "{tag}: {tool}");
    }
}

#[test]
fn a_pool_matches_by_exact_name_first_then_by_one_substring_and_never_by_two() {
    let pools = json!({"usable": true, "reason": null, "pools": [
        {"name": "Gemini Flash", "usable": true, "reason": null},
        {"name": "Gemini", "usable": false, "reason": "pool_full"},
        {"name": "Claude and GPT", "usable": true, "reason": null},
    ]});
    assert_eq!(pick_pool(&pools, "gemini")["reason"], json!("pool_full"));
    assert_eq!(pick_pool(&pools, "GEMINI")["name"], json!("Gemini"));
    assert_eq!(pick_pool(&pools, "claude")["name"], json!("Claude and GPT"));
    let two = json!({"pools": [{"name": "Gemini Flash"}, {"name": "Gemini Pro"}]});
    assert_eq!(pick_pool(&two, "gemini")["reason"], json!("ambiguous_pool"));
    assert_eq!(pick_pool(&two, "gemini")["usable"], json!(false));
    assert_eq!(
        pick_pool(&two, "gemini")["pools"],
        json!(["Gemini Flash", "Gemini Pro"])
    );
    assert_eq!(pick_pool(&pools, "nope")["reason"], json!("unknown_pool"));
    assert_eq!(
        pick_pool(&pools, "nope")["pools"],
        json!(["Gemini Flash", "Gemini", "Claude and GPT"])
    );
}

#[test]
fn a_pool_of_a_tool_with_no_pools_gives_the_tools_own_verdict() {
    let none_yet = json!({"usable": true, "reason": null, "pools": []});
    let verdict = pick_pool(&none_yet, "claude");
    assert_eq!(verdict["usable"], json!(true));
    assert_eq!(verdict["reason"], Value::Null);
    let theirs = json!({"usable": null, "reason": "other_organization", "pools": []});
    let verdict = pick_pool(&theirs, "claude");
    assert_eq!(verdict["usable"], json!(false));
    assert_eq!(verdict["reason"], json!("other_organization"));
}

#[cfg(unix)]
#[test]
fn limits_with_a_pool_passes_the_reason_through_for_a_shell_or_another_organization() {
    let rig = rig_with("pool-through", planted_registry());
    assign_work(&rig);
    let args = json!({"tool": "agy", "pool": "claude"});
    let bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::LIMITS_SUMMARY, args.clone());
    assert_eq!(
        reply["pool"]["reason"],
        json!("other_organization"),
        "{reply}"
    );
    drop(bound);
    let _bound = bind_identity(None);
    let reply = read(&rig, ops::LIMITS_SUMMARY, args);
    assert_eq!(reply["pool"]["reason"], json!("no_session"), "{reply}");
    assert_eq!(reply["tool"]["reason"], json!("no_session"), "{reply}");
}

#[test]
fn a_row_with_an_empty_folder_is_dropped_and_never_placed_in_personal() {
    let mut reply = json!({
        "pages": [{"title": "unplaced", "folder": ""}, {"title": "placed", "folder": "/a"}],
        "sessions": [{"title": "unplaced", "folder": "", "modified": 1.0}],
    });
    scope_search(&mut reply, Some("personal"), &json!({}), &|_| {
        "personal".into()
    });
    assert_eq!(reply["pages"].as_array().unwrap().len(), 1);
    assert_eq!(reply["pages"][0]["title"], json!("placed"));
    assert_eq!(reply["sessions"], json!([]));
}

#[cfg(unix)]
#[test]
fn account_ids_in_the_summary_are_opaque_stable_and_resolve_back() {
    let rig = rig("opaque-ids");
    assign_work(&rig);
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let first = read(&rig, ops::ACCOUNTS_SUMMARY, json!({}));
    let text = first.to_string();
    for raw in ["email:", "erin@", "work-corp", "acc-work"] {
        assert!(!text.contains(raw), "{raw} leaked in {text}");
    }
    let rows = first["tools"]["claude"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let ids: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_ne!(ids[0], ids[1]);
    assert_eq!(
        Some(ids[0].to_string()),
        rig.ops
            .opaque_account_id(ProviderId::CLAUDE_CODE, "acc-work")
    );
    let again = read(&rig, ops::ACCOUNTS_SUMMARY, json!({}));
    assert_eq!(first, again);
    assert_eq!(
        rig.ops
            .account_for_opaque(&caller(), "claude", ids[1])
            .as_deref(),
        Some("email:erin@work-corp.com")
    );
    assert_eq!(
        rig.ops.account_for_opaque(&caller(), "claude", "acc-work"),
        None
    );
    let far = rig
        .ops
        .opaque_account_id(ProviderId::CLAUDE_CODE, "acc-far")
        .unwrap();
    assert_eq!(rig.ops.account_for_opaque(&caller(), "claude", &far), None);
}

fn plant_claude(rig: &Rig) -> Vec<String> {
    notchling_engine::store::put_doc(
        &rig.data,
        Kind::Claude.doc(),
        r#"[
            {"id":"a1a1:0101","email":"ann@work-corp.com","plan":"max","needsLogin":false},
            {"id":"a2a2:0202","email":"bob@work-corp.com","plan":"pro","needsLogin":true},
            {"id":"a3a3:0303","email":"cat@far-secret.com","plan":"pro"},
            {"id":"a4a4:0404","email":"dan@lost-org.com","plan":"pro","organization":"zz-gone"},
            {"id":"a5a5:0505","email":"eve@plain-home.com","plan":"pro"}
        ]"#,
    )
    .unwrap();
    let orgs = Organizations::new(&rig.data).with_home(&rig.home);
    orgs.set_organization(Kind::Claude, "a1a1:0101", &rig.work)
        .unwrap();
    orgs.set_organization(Kind::Claude, "a2a2:0202", &rig.work)
        .unwrap();
    orgs.set_organization(Kind::Claude, "a3a3:0303", PERSONAL_ID)
        .unwrap();
    let lane = Lane {
        name: "cats-private-lane".into(),
        path: rig.home.join("lanes/cats").display().to_string(),
        account_id: "a2a2:0202".into(),
        email: "bob@work-corp.com".into(),
        folder: None,
        temporary: false,
    };
    LaneStore::new(&rig.home, &rig.data).save(&[lane]).unwrap();
    set_live_claude(rig, "a1a1", "0101", "ann@work-corp.com");
    LaneStore::new(&rig.home, &rig.data)
        .all()
        .iter()
        .map(|l| l.name.clone())
        .collect()
}

fn set_live_claude(rig: &Rig, account: &str, organization: &str, email: &str) {
    let id = format!("{account}:{organization}");
    std::fs::write(
        rig.home.join(".claude.json"),
        json!({"oauthAccount": {
            "accountUuid": account,
            "organizationUuid": organization,
            "emailAddress": email,
        }})
        .to_string(),
    )
    .unwrap();
    rig.chain.put(
        LIVE_SERVICE,
        "me",
        &json!({"claudeAiOauth": {"accessToken": format!("test-access-{account}")}}).to_string(),
    );
    rig.http.answer(
        PROFILE_URL,
        200,
        &crate::accounts_ops_tests::profile(&id, email),
    );
    rig.claude.sync().unwrap();
}

#[cfg(unix)]
#[test]
fn accounts_summary_lists_claude_code_accounts_by_opaque_id() {
    let rig = rig("claude-rows");
    let names = plant_claude(&rig);
    assert_eq!(names, ["cats-private-lane"]);
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::ACCOUNTS_SUMMARY, json!({}));
    let rows = reply["tools"]["claude"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{reply}");
    let first = &rows[0];
    let second = &rows[1];
    assert_eq!(first["name"], json!("a***@w***.com"));
    assert_eq!(first["organization"], json!(rig.work));
    assert_eq!(first["active"], json!(true));
    assert_eq!(first["needsLogin"], json!(false));
    assert_eq!(first["lane"], json!(null));
    assert_eq!(second["name"], json!("b***@w***.com"));
    assert_eq!(second["active"], json!(false));
    assert_eq!(second["needsLogin"], json!(true));
    assert!(first["plan"].is_string());
    assert_eq!(
        first["id"].as_str().map(str::to_string),
        rig.ops
            .opaque_account_id(ProviderId::CLAUDE_CODE, "a1a1:0101")
    );
    let lane = second["lane"].as_str().unwrap();
    assert!(lane.starts_with("lane-") && lane.len() == 21, "{lane}");
    let text = reply.to_string();
    for planted in [
        "cats-private-lane",
        "a1a1:0101",
        "a2a2:0202",
        "a3a3:0303",
        "a4a4:0404",
        "a5a5:0505",
        "ann@",
        "bob@",
        "cat@",
        "dan@",
        "eve@",
        "work-corp",
        "email:",
        "lanes/cats",
    ] {
        assert!(!text.contains(planted), "{planted} leaked in {text}");
    }
}

#[cfg(unix)]
#[test]
fn a_claude_account_with_no_organization_field_is_personal_and_an_unknown_one_is_left_out() {
    let rig = rig("claude-strict");
    plant_claude(&rig);
    let _bound = bind_identity(Some(who(true, "s9", Some(PERSONAL_ID))));
    let reply = read(&rig, ops::ACCOUNTS_SUMMARY, json!({}));
    let names: Vec<&str> = reply["tools"]["claude"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["c***@f***.com", "e***@p***.com"], "{reply}");
    assert!(!reply.to_string().contains("d***@l***.com"));
}

#[cfg(unix)]
#[test]
fn limits_for_claude_show_the_stored_hits_of_the_callers_accounts_only() {
    use notchling_engine::delegate::quota::Detected;
    use notchling_engine::delegate::quota_switch::Report;
    let rig = rig("claude-hits");
    assign_work(&rig);
    let quota = rig.ops.limits.claude_quota();
    for (account, label) in [("acc-work", "week"), ("acc-far", "5h")] {
        quota.record(
            Tool::Claude,
            Report {
                account: account.into(),
                model: None,
                hit: Detected {
                    label: label.into(),
                    resets_in: Some(3_600.0),
                },
            },
            NOW,
        );
    }
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "claude"}));
    let hits = reply["tool"]["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "{reply}");
    assert_eq!(hits[0]["label"], json!("week"));
    assert_eq!(hits[0]["resetsAt"], json!(NOW + 3_600.0));
    assert_eq!(
        hits[0]["account"].as_str().map(str::to_string),
        rig.ops
            .opaque_account_id(ProviderId::CLAUDE_CODE, "acc-work")
    );
    let text = reply.to_string();
    for planted in ["acc-work", "acc-far", "work-corp", "far-secret"] {
        assert!(!text.contains(planted), "{planted} leaked in {text}");
    }
}

#[path = "reads_history_tests.rs"]
mod history_tests;

#[test]
fn an_estimated_window_says_projected_and_the_reading_says_its_age() {
    let ready = Ready {
        usable: true,
        reason: Some("stale"),
        fetched: Some(100.0),
        age_secs: Some(7200.0),
        pools: vec![quota::PoolReady {
            name: "Gemini Models".into(),
            usable: true,
            reason: Some("stale"),
            windows: vec![
                Window {
                    projected: true,
                    label: "Week".into(),
                    percent: 0.0,
                    resets_at: None,
                },
                Window {
                    projected: false,
                    label: "5h".into(),
                    percent: 40.0,
                    resets_at: Some(500.0),
                },
            ],
        }],
    };
    let value = ready_value(&ready);
    assert_eq!(value["ageSecs"], json!(7200.0));
    let windows = &value["pools"][0]["windows"];
    assert_eq!(windows[0]["projected"], json!(true));
    assert!(windows[1].get("projected").is_none());
}
