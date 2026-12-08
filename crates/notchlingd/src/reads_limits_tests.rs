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
