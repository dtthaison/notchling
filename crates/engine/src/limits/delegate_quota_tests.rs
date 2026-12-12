use super::DelegateQuota;
use crate::delegate::options::Tool;
use crate::delegate::quota_switch::Report;
use serde_json::json;

const NOW: f64 = 1_800_000_000.0;

fn report(account: &str, model: Option<&str>, label: &str, resets_in: f64) -> Report {
    serde_json::from_value(json!({
        "account": account,
        "model": model,
        "hit": {
            "label": label,
            "resetsIn": resets_in,
        }
    }))
    .unwrap()
}

#[test]
fn clears_matching_hit() {
    let quota = DelegateQuota::default();
    quota.record(
        Tool::Agy,
        report("first", Some("gemini-4-carbon"), "individual", 3600.0),
        NOW,
    );
    assert!(quota.clear("first", Tool::Agy, "gemini-4-carbon", NOW + 10.0));
    assert!(quota.hits(NOW + 10.0).is_empty());
}

#[test]
fn keeps_another_accounts_hit() {
    let quota = DelegateQuota::default();
    quota.record(
        Tool::Agy,
        report("first", Some("gemini-4-carbon"), "individual", 3600.0),
        NOW,
    );
    quota.record(
        Tool::Agy,
        report("second", Some("gemini-4-carbon"), "individual", 3600.0),
        NOW,
    );
    assert!(quota.clear("first", Tool::Agy, "gemini-4-carbon", NOW + 10.0));
    let remaining = quota.hits(NOW + 10.0);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].account, "second");
}

#[test]
fn keeps_hit_for_another_pool_or_model() {
    let quota = DelegateQuota::default();
    quota.record(
        Tool::Agy,
        report("first", Some("gemini-4-hydrogen"), "individual", 3600.0),
        NOW,
    );
    quota.record(
        Tool::Agy,
        report("first", Some("gemini-4-carbon"), "shared", 3600.0),
        NOW,
    );
    assert!(!quota.clear("first", Tool::Agy, "claude-sonnet-4-5", NOW + 10.0));
    assert_eq!(quota.hits(NOW + 10.0).len(), 2);
    assert!(quota.clear("first", Tool::Agy, "gemini-4-carbon", NOW + 10.0));
    let remaining = quota.hits(NOW + 10.0);
    assert_eq!(remaining.len(), 1);
    assert_eq!(
        remaining[0].quota.model.as_deref(),
        Some("gemini-4-hydrogen")
    );
}

#[test]
fn returns_false_when_nothing_matched() {
    let quota = DelegateQuota::default();
    assert!(!quota.clear("first", Tool::Agy, "gemini-4-carbon", NOW));
    quota.record(
        Tool::Agy,
        report("first", Some("gemini-4-carbon"), "individual", 60.0),
        NOW,
    );
    assert!(!quota.clear("first", Tool::Agy, "gemini-4-carbon", NOW + 120.0));
}

#[test]
fn codex_reconsiders_a_finished_hit_but_coalesces_pending_reports() {
    use crate::delegate::quota_switch::Progress;
    let quota = DelegateQuota::default();
    let hit = |now| quota.record(Tool::Codex, report("first", None, "limit", 3600.0), now);
    let mut entry = hit(NOW);
    for answer in [
        Progress::Ignored,
        Progress::NoRoom {
            tried: vec!["first".into()],
        },
    ] {
        quota.finish(entry.id, answer);
        entry = hit(entry.at + 10.0);
        assert_eq!(entry.progress, Progress::Pending);
        assert_eq!(hit(entry.at + 1.0).id, entry.id);
        assert_eq!(quota.hits(entry.at).len(), 1);
    }
}
