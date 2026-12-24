use super::*;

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

struct AgyAccounts;

impl notchling_engine::limits::sources::ProviderSource for AgyAccounts {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<notchling_engine::limits::sources::ProviderAccountInfo> {
        ["acc-work", "acc-far"]
            .into_iter()
            .map(
                |id| notchling_engine::limits::sources::ProviderAccountInfo {
                    id: id.into(),
                    email: format!("{id}@example.invalid"),
                    needs_login: false,
                    switchable: true,
                },
            )
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        Some("acc-work".into())
    }

    fn usage_report(&self, _: &str) -> Option<notchling_engine::limits::report::UsageReport> {
        None
    }

    fn switch_to(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(unix)]
#[test]
fn limits_for_agy_show_the_stored_hits_of_the_callers_accounts_only() {
    let rig = rig_seen("agy-hits", ProviderRegistry::new(), Some(10.0));
    notchling_engine::store::put_doc(
        &rig.data,
        Kind::Antigravity.doc(),
        r#"{"accounts":[
            {"id":"acc-work","email":"alice@work-corp.com"},
            {"id":"acc-far","email":"bob@far-secret.com"}
        ]}"#,
    )
    .unwrap();
    Organizations::new(&rig.data)
        .with_home(&rig.home)
        .set_organization(Kind::Antigravity, "acc-work", &rig.work)
        .unwrap();
    rig.ops
        .limits
        .set_antigravity(Arc::new(AgyAccounts), Box::new(|| true));
    rig.ops
        .limits
        .call(
            crate::limits_ops::LIMITS_SET_MODE,
            &json!({"provider": "antigravity", "mode": "notify"}),
        )
        .unwrap();
    for (account, label) in [("acc-work", "individual"), ("acc-far", "weekly")] {
        rig.ops
            .limits
            .call(
                ops::DELEGATE_QUOTA,
                &json!({"tool": "agy", "account": account, "model": "gemini-4-carbon",
                        "hit": {"label": label, "resetsIn": 3600}}),
            )
            .unwrap();
    }
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "agy"}));
    let hits = reply["tool"]["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "{reply}");
    assert_eq!(hits[0]["label"], json!("individual"));
    assert_eq!(hits[0]["resetsAt"], json!(NOW + 3_600.0));
    assert_eq!(hits[0]["model"], json!("gemini-4-carbon"));
    assert!(
        hits[0]["pool"].as_str().is_some_and(|p| !p.is_empty()),
        "{reply}"
    );
    assert_eq!(
        hits[0]["account"].as_str().map(str::to_string),
        rig.ops
            .opaque_account_id(ProviderId::ANTIGRAVITY, "acc-work")
    );
    let text = reply.to_string();
    for planted in ["acc-work", "acc-far", "work-corp", "far-secret"] {
        assert!(!text.contains(planted), "{planted} leaked in {text}");
    }
}

struct FourAgy;

const FOUR: [(&str, f64, f64); 5] = [
    ("agy-1", 10.0, 20.0),
    ("agy-2", 97.0, 5.0),
    ("agy-3", 40.0, 100.0),
    ("agy-4", 0.0, 0.0),
    ("agy-far", 50.0, 50.0),
];

impl notchling_engine::limits::sources::ProviderSource for FourAgy {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<notchling_engine::limits::sources::ProviderAccountInfo> {
        FOUR.iter()
            .map(
                |(id, _, _)| notchling_engine::limits::sources::ProviderAccountInfo {
                    id: (*id).into(),
                    email: format!("{id}@example.invalid"),
                    needs_login: *id == "agy-4",
                    switchable: true,
                },
            )
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        Some("agy-2".into())
    }

    fn usage_report(&self, id: &str) -> Option<notchling_engine::limits::report::UsageReport> {
        use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
        let (_, gemini, third) = FOUR.iter().find(|(own, _, _)| *own == id)?;
        let group = |name: &str, percent: f64| Group {
            name: Some(name.into()),
            bars: vec![Bar {
                label: "Week".into(),
                kind: BarKind::Week,
                percent,
                resets_at: Some(NOW + 7_200.0),
                projected: false,
            }],
        };
        Some(UsageReport {
            groups: vec![
                group("Gemini Models", *gemini),
                group("Claude and GPT models", *third),
            ],
            fetched: NOW - 60.0,
        })
    }

    fn switch_to(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(unix)]
#[test]
fn limits_for_agy_show_every_account_of_the_callers_organization_with_its_pools() {
    let rig = rig_seen("agy-four", ProviderRegistry::new(), Some(10.0));
    let docs: Vec<Value> = FOUR
        .iter()
        .map(|(id, _, _)| json!({"id": id, "email": format!("{id}@example.invalid")}))
        .collect();
    notchling_engine::store::put_doc(
        &rig.data,
        Kind::Antigravity.doc(),
        &json!({ "accounts": docs }).to_string(),
    )
    .unwrap();
    let orgs = Organizations::new(&rig.data).with_home(&rig.home);
    for (id, _, _) in &FOUR[..4] {
        orgs.set_organization(Kind::Antigravity, id, &rig.work)
            .unwrap();
    }
    rig.ops
        .limits
        .set_antigravity(Arc::new(FourAgy), Box::new(|| true));
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "agy"}));
    let accounts = reply["tool"]["accounts"].as_array().unwrap();
    assert_eq!(accounts.len(), 4, "{reply}");
    for (row, (id, gemini, third)) in accounts.iter().zip(FOUR.iter()) {
        assert_eq!(
            row["account"].as_str().map(str::to_string),
            rig.ops.opaque_account_id(ProviderId::ANTIGRAVITY, id),
            "{reply}"
        );
        assert_eq!(row["active"], json!(*id == "agy-2"));
        assert_eq!(row["signedOut"], json!(*id == "agy-4"));
        assert_eq!(row["fetched"], json!(NOW - 60.0));
        assert_eq!(row["pools"][0]["name"], json!("Gemini Models"));
        assert_eq!(row["pools"][0]["windows"][0]["percent"], json!(gemini));
        assert_eq!(row["pools"][1]["name"], json!("Claude and GPT models"));
        assert_eq!(row["pools"][1]["windows"][0]["percent"], json!(third));
    }
    let text = reply.to_string();
    for planted in ["agy-1@", "agy-far", "example.invalid"] {
        assert!(!text.contains(planted), "{planted} leaked in {text}");
    }
}

#[cfg(unix)]
#[test]
fn limits_after_a_move_keep_the_full_login_full_until_reset_and_the_others_reading() {
    let rig = rig_seen("agy-move", ProviderRegistry::new(), Some(10.0));
    let docs: Vec<Value> = FOUR
        .iter()
        .map(|(id, _, _)| json!({"id": id, "email": format!("{id}@example.invalid")}))
        .collect();
    notchling_engine::store::put_doc(
        &rig.data,
        Kind::Antigravity.doc(),
        &json!({ "accounts": docs }).to_string(),
    )
    .unwrap();
    let orgs = Organizations::new(&rig.data).with_home(&rig.home);
    for (id, _, _) in &FOUR[..4] {
        orgs.set_organization(Kind::Antigravity, id, &rig.work)
            .unwrap();
    }
    rig.ops
        .limits
        .set_antigravity(Arc::new(FourAgy), Box::new(|| true));
    rig.ops
        .limits
        .call(
            crate::limits_ops::LIMITS_SET_MODE,
            &json!({"provider": "antigravity", "mode": "notifyAndSwitch"}),
        )
        .unwrap();
    let reply = rig
        .ops
        .limits
        .call(
            ops::DELEGATE_QUOTA,
            &json!({"tool": "agy", "account": "agy-2", "model": "gemini-4-carbon",
                    "hit": {"label": "weekly", "resetsIn": 3600}}),
        )
        .unwrap();
    assert_eq!(reply["progress"]["state"], json!("switched"), "{reply}");
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "agy"}));
    let accounts = reply["tool"]["accounts"].as_array().unwrap();
    let row = |id: &str| {
        let opaque = rig.ops.opaque_account_id(ProviderId::ANTIGRAVITY, id);
        accounts
            .iter()
            .find(|row| row["account"].as_str().map(str::to_string) == opaque)
            .unwrap()
            .clone()
    };
    let full = row("agy-2");
    assert_eq!(full["pools"][0]["name"], json!("Gemini Models"), "{reply}");
    assert_eq!(full["pools"][0]["windows"][0]["percent"], json!(100.0));
    assert_eq!(
        full["pools"][0]["windows"][0]["resetsAt"],
        json!(NOW + 3_600.0)
    );
    assert_eq!(full["pools"][1]["windows"][0]["percent"], json!(5.0));
    let other = row("agy-1");
    assert_eq!(other["pools"][0]["windows"][0]["percent"], json!(10.0));
    assert_eq!(other["pools"][1]["windows"][0]["percent"], json!(20.0));
}

struct LowAgy;

impl notchling_engine::limits::sources::ProviderSource for LowAgy {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<notchling_engine::limits::sources::ProviderAccountInfo> {
        ["agy-a", "agy-b"]
            .into_iter()
            .map(
                |id| notchling_engine::limits::sources::ProviderAccountInfo {
                    id: id.into(),
                    email: format!("{id}@example.invalid"),
                    needs_login: false,
                    switchable: true,
                },
            )
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        Some("agy-a".into())
    }

    fn usage_report(&self, _: &str) -> Option<notchling_engine::limits::report::UsageReport> {
        use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
        let group = |name: &str, percent: f64| Group {
            name: Some(name.into()),
            bars: vec![Bar {
                label: "5h".into(),
                kind: BarKind::Session,
                percent,
                resets_at: Some(NOW + 18_000.0),
                projected: false,
            }],
        };
        Some(UsageReport {
            groups: vec![
                group("Gemini Models", 4.0),
                group("Claude and GPT models", 0.0),
            ],
            fetched: NOW - 60.0,
        })
    }

    fn switch_to(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(unix)]
#[test]
fn limits_for_agy_show_a_pool_out_when_every_account_has_hit_its_individual_quota() {
    let mut registry = ProviderRegistry::new();
    registry.register(Arc::new(Planted {
        id: ProviderId::ANTIGRAVITY,
        state: ProviderState {
            accounts: vec![
                ProviderAccount::new("agy-a", "agy-a@example.invalid", None),
                ProviderAccount::new("agy-b", "agy-b@example.invalid", None),
            ],
            active_id: Some("agy-a".into()),
            ..ProviderState::default()
        },
    }));
    let rig = rig_seen("agy-all-out", registry, Some(10.0));
    notchling_engine::store::put_doc(
        &rig.data,
        Kind::Antigravity.doc(),
        r#"{"accounts":[
            {"id":"agy-a","email":"agy-a@example.invalid"},
            {"id":"agy-b","email":"agy-b@example.invalid"}
        ]}"#,
    )
    .unwrap();
    let orgs = Organizations::new(&rig.data).with_home(&rig.home);
    for id in ["agy-a", "agy-b"] {
        orgs.set_organization(Kind::Antigravity, id, &rig.work)
            .unwrap();
    }
    rig.ops
        .limits
        .set_antigravity(Arc::new(LowAgy), Box::new(|| true));
    rig.ops
        .limits
        .call(
            crate::limits_ops::LIMITS_SET_MODE,
            &json!({"provider": "antigravity", "mode": "notifyAndSwitch"}),
        )
        .unwrap();
    let hit = |account: &str| {
        rig.ops
            .limits
            .call(
                ops::DELEGATE_QUOTA,
                &json!({"tool": "agy", "account": account, "model": "gemini-4-carbon",
                        "hit": {"label": "individual", "resetsIn": 3600}}),
            )
            .unwrap();
    };
    let gemini = |reply: &Value| {
        reply["tool"]["pools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|pool| pool["name"] == json!("Gemini Models"))
            .cloned()
    };
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    hit("agy-a");
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "agy"}));
    assert!(
        gemini(&reply).is_none_or(|pool| pool["usable"] == json!(true)),
        "{reply}"
    );
    hit("agy-b");
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "agy"}));
    let pool = gemini(&reply).unwrap_or_else(|| panic!("no Gemini pool in {reply}"));
    assert_eq!(pool["usable"], json!(false), "{reply}");
    assert_eq!(pool["reason"], json!("pool_full"), "{reply}");
}

#[cfg(unix)]
#[test]
fn a_tool_account_whose_owner_is_not_known_is_not_counted_as_personal() {
    let mut registry = ProviderRegistry::new();
    registry.register(Arc::new(Planted {
        id: ProviderId::ANTIGRAVITY,
        state: ProviderState {
            accounts: vec![
                ProviderAccount::new("agy-stray", "stray@example.invalid", None),
                ProviderAccount::new("agy-own", "own@example.invalid", None),
            ],
            active_id: Some("agy-stray".into()),
            ..ProviderState::default()
        },
    }));
    let rig = rig_seen("agy-stray", registry, Some(10.0));
    notchling_engine::store::put_doc(
        &rig.data,
        Kind::Antigravity.doc(),
        r#"{"accounts":[{"id":"agy-own","email":"own@example.invalid"}]}"#,
    )
    .unwrap();
    let _bound = bind_identity(Some(who(true, "s2", Some(PERSONAL_ID))));
    let found = |id: &str| {
        let opaque = rig
            .ops
            .opaque_account_id(ProviderId::ANTIGRAVITY, id)
            .unwrap();
        rig.ops.account_for_opaque(&caller(), "agy", &opaque)
    };
    assert_eq!(found("agy-own").as_deref(), Some("agy-own"));
    assert_eq!(found("agy-stray"), None);
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "agy"}));
    assert_eq!(
        reply["tool"]["reason"],
        json!("other_organization"),
        "{reply}"
    );
}

#[derive(Default)]
struct ThreeClaudes {
    reading: std::sync::Mutex<Option<f64>>,
    asked: std::sync::atomic::AtomicUsize,
}

impl ThreeClaudes {
    fn ask(&self) {
        self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    fn asked(&self) -> usize {
        self.asked.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl notchling_engine::limits::sources::ClaudeSource for ThreeClaudes {
    fn sync_usage(&self) {
        self.ask();
    }
    fn recheck_logins(&self) {
        self.ask();
    }
    fn accounts(&self) -> Vec<notchling_engine::limits::sources::AccountInfo> {
        [
            ("a1a1:0101", "ann@work-corp.com", false),
            ("a2a2:0202", "bob@work-corp.com", true),
            ("a3a3:0303", "cat@far-secret.com", false),
        ]
        .into_iter()
        .map(
            |(id, email, needs_login)| notchling_engine::limits::sources::AccountInfo {
                id: id.into(),
                email: email.into(),
                needs_login,
            },
        )
        .collect()
    }
    fn active_id(&self) -> Option<String> {
        Some("a1a1:0101".into())
    }
    fn usage(&self, id: &str) -> Option<AccountUsage> {
        let fetched = match id {
            "a1a1:0101" => (*self.reading.lock().unwrap())?,
            _ => NOW,
        };
        Some(parse_usage(
            &json!({
                "five_hour": {"utilization": 42.0},
                "seven_day": {"utilization": 7.0},
                "seven_day_opus": {"utilization": 3.0},
            }),
            fetched,
        ))
    }
    fn lanes(&self) -> Vec<notchling_engine::limits::sources::LaneInfo> {
        Vec::new()
    }
    fn switch_to(&self, _: &str) -> Result<(), String> {
        self.ask();
        Ok(())
    }
    fn switch_lane(&self, _: &str, _: &str) -> Result<(), String> {
        self.ask();
        Ok(())
    }
}

fn three_claudes(tag: &str, reading: Option<f64>) -> (Rig, Arc<ThreeClaudes>) {
    let rig = rig_seen(tag, ProviderRegistry::new(), Some(10.0));
    plant_claude(&rig);
    let claude = Arc::new(ThreeClaudes::default());
    *claude.reading.lock().unwrap() = reading;
    rig.ops.limits.set_claude(claude.clone(), Arc::new(NoJobs));
    (rig, claude)
}

fn claude_tool(rig: &Rig) -> Value {
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    read(rig, ops::LIMITS_SUMMARY, json!({"tool": "claude"}))["tool"].clone()
}

#[cfg(unix)]
#[test]
fn limits_for_claude_list_every_account_of_the_callers_organization_and_start_nothing() {
    let (rig, claude) = three_claudes("claude-rows", Some(NOW));
    let before = claude.asked();
    let tool = claude_tool(&rig);
    let rows = tool["accounts"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{tool}");
    assert_eq!(rows[0]["name"], json!("a***@w***.com"));
    assert_eq!(rows[0]["active"], json!(true));
    assert_eq!(rows[0]["signedOut"], json!(false));
    assert_eq!(rows[0]["fetched"], json!(NOW));
    assert_eq!(rows[0]["pools"][0]["windows"][0]["percent"], json!(42.0));
    assert_eq!(rows[1]["name"], json!("b***@w***.com"));
    assert_eq!(rows[1]["active"], json!(false));
    assert_eq!(rows[1]["signedOut"], json!(true));
    let text = tool.to_string();
    for planted in ["a1a1", "a2a2", "a3a3", "work-corp", "far-secret"] {
        assert!(!text.contains(planted), "{planted} leaked in {text}");
    }
    assert_eq!(claude.asked(), before);
}

#[cfg(unix)]
#[test]
fn a_claude_account_is_off_unless_it_is_turned_on_for_delegated_work() {
    let (rig, _) = three_claudes("claude-off", Some(NOW));
    let states = |rig: &Rig| {
        claude_tool(rig)["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| (a["off"] == json!(true), a["reachable"] == json!(true)))
            .collect::<Vec<_>>()
    };
    assert_eq!(states(&rig), [(true, false), (true, false)]);
    let file = rig
        ._limits_tmp
        .path(crate::delegate_claude_ops::SETTINGS_FILE);
    notchling_engine::settings::Settings::open(&file)
        .unwrap()
        .set("delegateClaudeAccounts", json!(["a2a2:0202"]))
        .unwrap();
    assert_eq!(states(&rig), [(true, false), (false, true)]);
}

#[cfg(unix)]
#[test]
fn a_stored_claude_hit_shows_in_the_one_pool_of_its_account() {
    use notchling_engine::delegate::quota::Detected;
    use notchling_engine::delegate::quota_switch::Report;
    let (rig, _) = three_claudes("claude-row-hit", Some(NOW));
    rig.ops.limits.claude_quota().record(
        Tool::Claude,
        Report {
            account: "a2a2:0202".into(),
            model: None,
            hit: Detected {
                label: "week".into(),
                resets_in: Some(3_600.0),
            },
        },
        NOW,
    );
    let tool = claude_tool(&rig);
    let pools = tool["accounts"][1]["pools"].as_array().unwrap();
    assert_eq!(pools.len(), 1, "{tool}");
    let week = pools[0]["windows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["label"] == json!("Week"))
        .unwrap();
    assert_eq!(week["percent"], json!(100.0));
    assert_eq!(week["resetsAt"], json!(NOW + 3_600.0));
}

#[cfg(unix)]
#[test]
fn the_active_claude_windows_are_the_same_with_watching_on_and_off() {
    let (rig, _) = three_claudes("claude-watch", Some(NOW));
    let config = rig.ops.limits.config();
    assert!(rig.ops.limits.tick_at(NOW));
    let on = claude_tool(&rig);
    assert_eq!(on["pools"][0]["windows"][0]["percent"], json!(42.0), "{on}");
    config.set_mode(&CLAUDE, LimitMode::Off).unwrap();
    assert!(rig.ops.limits.tick_at(NOW));
    let off = claude_tool(&rig);
    assert_eq!(off["pools"], on["pools"], "{off}");
    assert_eq!(off["usable"], on["usable"]);
}

#[cfg(unix)]
#[test]
fn with_watching_off_an_old_or_missing_claude_reading_gives_no_windows() {
    let stale = NOW - notchling_engine::limits::logic::IN_USE_FRESH_FOR - 1.0;
    for reading in [Some(stale), None] {
        let (rig, claude) = three_claudes("claude-stale", reading);
        rig.ops
            .limits
            .config()
            .set_mode(&CLAUDE, LimitMode::Off)
            .unwrap();
        let before = claude.asked();
        let tool = claude_tool(&rig);
        let windows: usize = tool["pools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["windows"].as_array().map_or(0, Vec::len))
            .sum();
        assert_eq!(windows, 0, "{reading:?} {tool}");
        assert_eq!(claude.asked(), before);
    }
}
