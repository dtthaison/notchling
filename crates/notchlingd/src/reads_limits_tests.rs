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
