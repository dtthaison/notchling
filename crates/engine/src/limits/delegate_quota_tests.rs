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
fn private_seats_reconsider_finished_hits_but_coalesce_pending_reports() {
    use crate::delegate::quota_switch::Progress;
    for tool in [Tool::Codex, Tool::Agy] {
        let quota = DelegateQuota::default();
        let hit = |now| quota.record(tool, report("first", None, "limit", 3600.0), now);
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
}

#[test]
fn move_updates_only_the_exhausted_pool_until_reset() {
    use crate::limits::report::{BarKind, UsageReport};
    let quota = DelegateQuota::default();
    let hit = quota.record(
        Tool::Agy,
        report("first", Some("claude-sonnet-5"), "weekly", 60.0),
        NOW,
    );
    let base = UsageReport::from_groups(vec![(Some("Gemini Models".into()), vec![])], NOW + 1.0);
    for (now, want) in [(NOW + 1.0, 2), (NOW + 60.0, 1)] {
        let mut report = Some(base.clone());
        super::show_hits(
            &mut report,
            std::slice::from_ref(&hit),
            "first",
            Tool::Agy,
            now,
        );
        let report = report.unwrap();
        assert!(report.groups[0].bars.is_empty());
        assert_eq!(report.groups.len(), want);
        if want == 2 {
            let bar = &report.groups[1].bars[0];
            assert_eq!(
                (bar.kind, bar.percent, bar.resets_at),
                (BarKind::Week, 100.0, Some(NOW + 60.0))
            );
        }
    }
}

#[test]
fn a_hit_with_no_room_or_a_failed_move_is_said_once() {
    use crate::delegate::quota_switch::Progress;
    let quota = DelegateQuota::default();
    let full = quota.record(Tool::Codex, report("first", None, "limit", 3600.0), NOW);
    quota.finish(
        full.id,
        Progress::NoRoom {
            tried: vec!["first".into()],
        },
    );
    let moved = quota.record(Tool::Codex, report("second", None, "limit", 3600.0), NOW);
    quota.finish(
        moved.id,
        Progress::Switched {
            account: "third".into(),
        },
    );
    let said: Vec<_> = quota.take_unsaid(NOW).into_iter().map(|e| e.id).collect();
    assert_eq!(said, vec![full.id]);
    assert!(quota.take_unsaid(NOW).is_empty());
    assert!(!quota.unmoved("first", Tool::Codex, "", NOW));
    assert!(quota.unmoved("second", Tool::Codex, "", NOW));
    let said: Vec<_> = quota.take_unsaid(NOW).into_iter().map(|e| e.id).collect();
    assert_eq!(said, vec![moved.id]);
    assert!(quota.take_unsaid(NOW).is_empty());
}

#[test]
fn a_codex_hit_without_a_reset_is_not_drawn_over_a_fresher_reading_with_room() {
    use crate::limits::report::{Bar, BarKind, UsageReport};
    let quota = DelegateQuota::default();
    let no_reset: Report = serde_json::from_value(json!({
        "account": "first", "model": null, "hit": {"label": "credits"}
    }))
    .unwrap();
    let hit = quota.record(Tool::Codex, no_reset, NOW);
    assert!(hit.quota.out.resets_at.is_none());
    let reading = |fetched: f64, percent: f64| UsageReport {
        groups: vec![crate::limits::report::Group {
            name: None,
            bars: vec![Bar {
                kind: BarKind::Session,
                label: "5h".into(),
                percent,
                resets_at: Some(NOW + 3600.0),
                projected: false,
            }],
        }],
        fetched,
    };
    let drawn = |report: UsageReport| {
        let mut report = Some(report);
        super::show_hits(
            &mut report,
            std::slice::from_ref(&hit),
            "first",
            Tool::Codex,
            NOW + 20.0,
        );
        report
            .unwrap()
            .bars()
            .map(|b| b.percent)
            .fold(0.0, f64::max)
    };
    assert_eq!(drawn(reading(NOW + 10.0, 20.0)), 20.0);
    assert_eq!(drawn(reading(NOW - 10.0, 20.0)), 100.0);
}
