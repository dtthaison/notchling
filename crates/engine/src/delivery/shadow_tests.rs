use super::autonomy::Condition;
use super::evidence::Facts;
use super::shadow::{
    entries, merge_missing, observe, open_pulls, report, settle, tally, would_merge, End, DAY,
};
use crate::sessions::testutil::TempDir;

fn full() -> Facts {
    Facts {
        ci_green: true,
        ci_main: Some("a".into()),
        main: Some("a".into()),
        author_model: Some("one".into()),
        reviewer_model: Some("two".into()),
        reviewer_approved: true,
        repro_checked: true,
        app_change: false,
        smoke_on_m1: true,
        queued: true,
        auto_revert: true,
    }
}

#[test]
fn full_evidence_off_the_floor_would_merge() {
    assert_eq!(would_merge(false, &full()), (true, Vec::new()));
}

#[test]
fn the_floor_never_would_merge() {
    let (would, because) = would_merge(true, &full());
    assert!(!would);
    assert_eq!(because.len(), 1);
}

#[test]
fn missing_evidence_is_named() {
    let mut facts = full();
    facts.repro_checked = false;
    facts.queued = false;
    let (would, because) = would_merge(false, &facts);
    assert!(!would);
    assert_eq!(because.len(), 2);
}

#[test]
fn an_observation_updates_one_open_row() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    observe(&data, "Octo/Hello", 7, "h1", false, vec!["x".into()], 100).unwrap();
    observe(&data, "octo/hello", 7, "h2", true, Vec::new(), 200).unwrap();
    let rows = entries(&data, Some("octo/hello")).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].head, "h2");
    assert!(rows[0].would_merge && rows[0].because.is_empty());
    assert_eq!((rows[0].first_seen, rows[0].seen), (100, 200));
    assert_eq!(open_pulls(&data, "octo/hello").unwrap(), vec![7]);
}

#[test]
fn settling_closes_the_row_once() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    observe(&data, "octo/hello", 7, "h1", true, Vec::new(), 100).unwrap();
    settle(&data, "octo/hello", 7, End::Merged, 300).unwrap();
    settle(&data, "octo/hello", 7, End::Closed, 400).unwrap();
    let rows = entries(&data, None).unwrap();
    assert_eq!(rows[0].end, End::Merged);
    assert_eq!(rows[0].ended_at, Some(300));
    assert!(open_pulls(&data, "octo/hello").unwrap().is_empty());
}

#[test]
fn open_is_not_settled() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    observe(&data, "octo/hello", 7, "h1", true, Vec::new(), 100).unwrap();
    settle(&data, "octo/hello", 7, End::Open, 300).unwrap();
    assert_eq!(entries(&data, None).unwrap()[0].end, End::Open);
}

#[test]
fn disagreements_are_the_ends_that_differ() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    for (n, would, end) in [
        (1, true, End::Merged),
        (2, false, End::Merged),
        (3, true, End::Closed),
        (4, false, End::Closed),
        (5, true, End::Open),
    ] {
        observe(&data, "octo/hello", n, "h", would, Vec::new(), 100).unwrap();
        settle(&data, "octo/hello", n, end, 150).unwrap();
    }
    let rows = entries(&data, None).unwrap();
    let counts = tally(&rows);
    assert_eq!((counts.seen, counts.open), (5, 1));
    assert_eq!((counts.agree, counts.disagree), (2, 2));
    assert_eq!((counts.merged, counts.closed), (2, 2));
    let made = report(&data, None, 100 + 8 * DAY).unwrap();
    let numbers: Vec<u64> = made.disagreements.iter().map(|e| e.pull).collect();
    assert_eq!(numbers, vec![2, 3]);
    assert_eq!(made.days, 8);
    assert!(made.compared);
}

#[test]
fn under_a_week_is_not_compared() {
    let tmp = TempDir::new("shadow");
    let data = tmp.path("data");
    observe(&data, "octo/hello", 1, "h", true, Vec::new(), 100).unwrap();
    settle(&data, "octo/hello", 1, End::Merged, 150).unwrap();
    let made = report(&data, None, 100 + 6 * DAY).unwrap();
    assert!(!made.compared);
    let none = report(&data, Some("octo/other"), 100 + 30 * DAY).unwrap();
    assert!(!none.compared && none.since.is_none());
}

#[test]
fn the_merge_switch_waits_for_the_pinned_gate_and_the_comparison() {
    assert_eq!(
        merge_missing(false, false),
        vec![Condition::GatePinned, Condition::ShadowCompared]
    );
    assert_eq!(merge_missing(false, true), vec![Condition::GatePinned]);
    assert_eq!(merge_missing(true, false), vec![Condition::ShadowCompared]);
    assert!(merge_missing(true, true).is_empty());
}
