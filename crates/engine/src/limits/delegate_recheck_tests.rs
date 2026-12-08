use super::delegate_quota::DelegateQuota;
use super::delegate_recheck::{judge, recheck, Reading};
use super::report::{Bar, BarKind, Group, UsageReport};
use crate::delegate::options::Tool;
use crate::delegate::quota::Detected;
use crate::delegate::quota_switch::Report;

const NOW: f64 = 1_000_000.0;

fn report(fetched: f64, pool: &str, used: f64) -> UsageReport {
    UsageReport {
        fetched,
        groups: vec![Group {
            name: Some(pool.into()),
            bars: vec![Bar {
                label: "Week".into(),
                kind: BarKind::Week,
                percent: used,
                resets_at: Some(NOW + 7_200.0),
                projected: false,
            }],
        }],
    }
}

fn hit(quota: &DelegateQuota, tool: Tool, account: &str, model: Option<&str>, label: &str) {
    quota.record(
        tool,
        Report {
            account: account.into(),
            model: model.map(str::to_string),
            hit: Detected {
                label: label.into(),
                resets_in: Some(3_600.0),
            },
        },
        NOW,
    );
}

fn reading<'a>(active: Option<&'a str>, report: Option<&'a UsageReport>) -> Reading<'a> {
    Reading {
        active,
        report,
        reached: false,
        needs_login: false,
    }
}

#[test]
fn room_in_the_pool_of_a_hit_clears_only_that_hit() {
    let quota = DelegateQuota::default();
    hit(&quota, Tool::Agy, "a", Some("gemini-4-carbon"), "weekly");
    hit(&quota, Tool::Agy, "a", Some("claude-sonnet-5"), "weekly");
    let mut fresh = report(NOW + 5.0, "Gemini Models", 13.0);
    fresh
        .groups
        .extend(report(NOW + 5.0, "Claude and GPT models", 100.0).groups);
    let done = recheck(
        &quota,
        Tool::Agy,
        &reading(Some("a"), Some(&fresh)),
        NOW + 10.0,
    );
    assert_eq!(done.cleared.len(), 1);
    assert_eq!(done.cleared[0].quota.out.pool, "Gemini Models");
    assert_eq!(done.kept.len(), 1);
    assert_eq!(done.kept[0].1, "pool_full");
    assert_eq!(quota.hits(NOW + 10.0).len(), 1);
}

#[test]
fn each_reason_to_keep_a_hit_is_named() {
    let quota = DelegateQuota::default();
    hit(&quota, Tool::Agy, "a", Some("gemini-4-carbon"), "weekly");
    let entry = quota.hits(NOW).remove(0);
    let room = report(NOW + 5.0, "Gemini Models", 13.0);
    let old = report(NOW - 5.0, "Gemini Models", 13.0);
    let ancient = report(NOW - 3_000.0, "Gemini Models", 13.0);
    let judged = |reading: Reading<'_>, now: f64| judge(&entry, Tool::Agy, &reading, now);
    assert_eq!(judged(reading(Some("a"), Some(&room)), NOW + 10.0), Ok(()));
    assert_eq!(
        judged(reading(Some("b"), Some(&room)), NOW + 10.0),
        Err("not_in_use")
    );
    assert_eq!(
        judged(reading(None, Some(&room)), NOW + 10.0),
        Err("not_in_use")
    );
    assert_eq!(
        judged(reading(Some("a"), None), NOW + 10.0),
        Err("no_reading")
    );
    assert_eq!(
        judged(reading(Some("a"), Some(&old)), NOW + 10.0),
        Err("older_than_hit")
    );
    assert_eq!(
        judged(reading(Some("a"), Some(&ancient)), NOW + 10.0),
        Err("stale")
    );
    let signed_out = Reading {
        needs_login: true,
        ..reading(Some("a"), Some(&room))
    };
    assert_eq!(judged(signed_out, NOW + 10.0), Err("signed_out"));
}

#[test]
fn a_window_that_has_reset_is_room_and_a_codex_limit_flag_is_not() {
    let quota = DelegateQuota::default();
    hit(&quota, Tool::Codex, "a", None, "weekly");
    let entry = quota.hits(NOW).remove(0);
    let full = report(NOW + 5.0, "Codex", 100.0);
    assert_eq!(
        judge(
            &entry,
            Tool::Codex,
            &reading(Some("a"), Some(&full)),
            NOW + 10.0
        ),
        Err("pool_full")
    );
    let reset = report(NOW + 8_000.0, "Codex", 100.0);
    assert_eq!(
        judge(
            &entry,
            Tool::Codex,
            &reading(Some("a"), Some(&reset)),
            NOW + 8_010.0
        ),
        Ok(())
    );
    let room = report(NOW + 5.0, "Codex", 10.0);
    let reached = Reading {
        reached: true,
        ..reading(Some("a"), Some(&room))
    };
    assert_eq!(
        judge(&entry, Tool::Codex, &reached, NOW + 10.0),
        Err("limit_reached")
    );
}
