use super::*;
use notchling_engine::accounts::antigravity::store::delegate::Holder;

struct ThreeAgy {
    third_switchable: bool,
}

impl notchling_engine::limits::sources::ProviderSource for ThreeAgy {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<notchling_engine::limits::sources::ProviderAccountInfo> {
        ["agy-a", "agy-b", "agy-c"]
            .into_iter()
            .map(
                |id| notchling_engine::limits::sources::ProviderAccountInfo {
                    id: id.into(),
                    email: format!("{id}@example.invalid"),
                    needs_login: false,
                    switchable: id != "agy-c" || self.third_switchable,
                },
            )
            .collect()
    }

    fn active_id(&self) -> Option<String> {
        Some("agy-a".into())
    }

    fn usage_report(&self, _: &str) -> Option<notchling_engine::limits::report::UsageReport> {
        use notchling_engine::limits::report::{Bar, BarKind, Group, UsageReport};
        let group = |name: &str| Group {
            name: Some(name.into()),
            bars: vec![
                Bar {
                    label: "5h".into(),
                    kind: BarKind::Session,
                    percent: 0.0,
                    resets_at: Some(NOW + 18_000.0),
                    projected: false,
                },
                Bar {
                    label: "Week".into(),
                    kind: BarKind::Week,
                    percent: 0.0,
                    resets_at: Some(NOW + 600_000.0),
                    projected: false,
                },
            ],
        };
        Some(UsageReport {
            groups: vec![group("Gemini Models"), group("Claude and GPT models")],
            fetched: NOW - 60.0,
        })
    }

    fn switch_to(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

fn gemini_pool(third_switchable: bool, mode: &str, held: Option<&str>) -> Value {
    let mut registry = ProviderRegistry::new();
    registry.register(Arc::new(Planted {
        id: ProviderId::ANTIGRAVITY,
        state: ProviderState {
            accounts: ["agy-a", "agy-b", "agy-c"]
                .into_iter()
                .map(|id| ProviderAccount::new(id, &format!("{id}@example.invalid"), None))
                .collect(),
            active_id: Some("agy-a".into()),
            ..ProviderState::default()
        },
    }));
    let rig = rig_seen("agy-issue-546", registry, Some(10.0));
    notchling_engine::store::put_doc(
        &rig.data,
        Kind::Antigravity.doc(),
        r#"{"accounts":[
            {"id":"agy-a","email":"agy-a@example.invalid"},
            {"id":"agy-b","email":"agy-b@example.invalid"},
            {"id":"agy-c","email":"agy-c@example.invalid"}
        ]}"#,
    )
    .unwrap();
    let orgs = Organizations::new(&rig.data).with_home(&rig.home);
    for id in ["agy-a", "agy-b", "agy-c"] {
        orgs.set_organization(Kind::Antigravity, id, &rig.work)
            .unwrap();
    }
    rig.ops
        .limits
        .set_antigravity(Arc::new(ThreeAgy { third_switchable }), Box::new(|| true));
    rig.ops
        .limits
        .call(
            crate::limits_ops::LIMITS_SET_MODE,
            &json!({"provider": "antigravity", "mode": mode}),
        )
        .unwrap();
    for account in ["agy-a", "agy-b"] {
        let args = json!({"tool": "agy", "account": account, "model": "gemini-4-carbon",
                "hit": {"label": "individual", "resetsIn": 3600}});
        rig.ops.limits.call(ops::DELEGATE_QUOTA, &args).unwrap();
    }
    if let Some(id) = held {
        let claims = Arc::new(crate::delegate_agy_ops::tests::FakeClaims::default());
        crate::delegate_agy_ops::AgyClaims::claim(
            claims.as_ref(),
            id,
            Holder {
                pid: None,
                start: None,
                until: None,
            },
        )
        .unwrap();
        rig.ops.limits.set_agy_claims(claims);
    }
    let _bound = bind_identity(Some(who(true, "s1", Some(&rig.work))));
    let reply = read(&rig, ops::LIMITS_SUMMARY, json!({"tool": "agy"}));
    reply["tool"].clone()
}

#[cfg(unix)]
#[test]
fn a_pool_reads_full_when_the_other_login_cannot_take_the_run() {
    let pool = gemini_pool(false, "notifyAndSwitch", None);
    assert_eq!(pool["usable"], json!(false), "{pool}");
    assert_eq!(pool["reason"], json!("pool_full"), "{pool}");
}

#[cfg(unix)]
#[test]
fn a_pool_reads_full_when_the_logins_may_not_be_switched_to() {
    let pool = gemini_pool(true, "notify", None);
    assert_eq!(pool["usable"], json!(false), "{pool}");
}

#[cfg(unix)]
#[test]
fn a_login_held_by_another_run_is_busy_and_not_room_for_the_pool() {
    let pool = gemini_pool(true, "notifyAndSwitch", Some("agy-c"));
    assert_eq!(pool["usable"], json!(false), "{pool}");
    assert_eq!(pool["reason"], json!("pool_full"), "{pool}");
}

#[cfg(unix)]
#[test]
fn a_free_third_login_keeps_the_pool_open() {
    let pool = gemini_pool(true, "notifyAndSwitch", None);
    assert_eq!(pool["usable"], json!(true), "{pool}");
}
