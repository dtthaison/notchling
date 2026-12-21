use super::metrics::{compute, Input};
use super::store::{projects, record, snapshots, ConfigNote, Snapshot, DOC, KEEP};
use notchling_engine::sessions::testutil::TempDir;
use notchling_engine::store;
use std::collections::BTreeMap;

fn snapshot(project: &str, week: &str, at: u64) -> Snapshot {
    let issues = BTreeMap::new();
    let metrics = compute(&Input {
        now: 1_796_472_000,
        days: 28,
        branch: "main",
        pulls: &[],
        runs: &[],
        issues: &issues,
    });
    Snapshot {
        project: project.into(),
        week: week.into(),
        days: 28,
        at,
        branch: "main".into(),
        config: ConfigNote {
            state: "valid".into(),
            hash: Some("abc".into()),
            problem: None,
        },
        complete: true,
        metrics,
    }
}

#[test]
fn a_snapshot_is_kept_and_read_back() {
    let tmp = TempDir::new("delivery-store");
    let data = tmp.path("data");
    let one = snapshot("octo/hello", "2026-W49", 100);
    record(&data, one.clone()).expect("record");
    assert_eq!(snapshots(&data, None).expect("read"), vec![one.clone()]);
    assert_eq!(
        snapshots(&data, Some("octo/hello")).expect("read"),
        vec![one]
    );
}

#[test]
fn the_same_week_is_replaced() {
    let tmp = TempDir::new("delivery-store");
    let data = tmp.path("data");
    record(&data, snapshot("octo/hello", "2026-W49", 100)).expect("first");
    let mut later = snapshot("octo/hello", "2026-W49", 200);
    later.complete = false;
    record(&data, later.clone()).expect("second");
    assert_eq!(snapshots(&data, None).expect("read"), vec![later]);
}

#[test]
fn the_same_week_with_other_days_is_another_snapshot() {
    let tmp = TempDir::new("delivery-store");
    let data = tmp.path("data");
    record(&data, snapshot("octo/hello", "2026-W49", 100)).expect("first");
    let mut other = snapshot("octo/hello", "2026-W49", 200);
    other.days = 90;
    record(&data, other).expect("second");
    assert_eq!(snapshots(&data, None).expect("read").len(), 2);
}

#[test]
fn different_weeks_are_appended_in_time_order() {
    let tmp = TempDir::new("delivery-store");
    let data = tmp.path("data");
    record(&data, snapshot("octo/hello", "2026-W49", 300)).expect("w49");
    record(&data, snapshot("octo/hello", "2026-W47", 100)).expect("w47");
    record(&data, snapshot("octo/hello", "2026-W48", 200)).expect("w48");
    let weeks: Vec<String> = snapshots(&data, None)
        .expect("read")
        .into_iter()
        .map(|s| s.week)
        .collect();
    assert_eq!(weeks, ["2026-W47", "2026-W48", "2026-W49"]);
}

#[test]
fn only_the_newest_are_kept_per_project() {
    let tmp = TempDir::new("delivery-store");
    let data = tmp.path("data");
    record(&data, snapshot("octo/other", "2026-W01", 5)).expect("other");
    for n in 0..(KEEP as u64 + 8) {
        record(&data, snapshot("octo/hello", &format!("w{n:03}"), 1000 + n)).expect("record");
    }
    let hello = snapshots(&data, Some("octo/hello")).expect("read");
    assert_eq!(hello.len(), KEEP);
    assert_eq!(hello.first().map(|s| s.week.as_str()), Some("w008"));
    assert_eq!(hello.last().map(|s| s.week.as_str()), Some("w059"));
    assert_eq!(snapshots(&data, Some("octo/other")).expect("read").len(), 1);
}

#[test]
fn projects_are_listed_once_and_sorted() {
    let tmp = TempDir::new("delivery-store");
    let data = tmp.path("data");
    record(&data, snapshot("octo/zed", "2026-W49", 1)).expect("zed");
    record(&data, snapshot("octo/hello", "2026-W48", 2)).expect("hello");
    record(&data, snapshot("octo/hello", "2026-W49", 3)).expect("hello again");
    assert_eq!(
        projects(&data).expect("projects"),
        ["octo/hello", "octo/zed"]
    );
}

#[test]
fn a_corrupt_document_reads_empty_and_is_replaced_on_record() {
    let tmp = TempDir::new("delivery-store");
    let data = tmp.path("data");
    store::put_doc(&data, DOC, "{ this is not json").expect("put");
    assert!(snapshots(&data, None).expect("read").is_empty());
    assert!(projects(&data).expect("projects").is_empty());
    let fresh = snapshot("octo/hello", "2026-W49", 100);
    record(&data, fresh.clone()).expect("record");
    assert_eq!(snapshots(&data, None).expect("read"), vec![fresh]);
}

#[test]
fn another_version_reads_empty() {
    let tmp = TempDir::new("delivery-store");
    let data = tmp.path("data");
    store::put_doc(&data, DOC, r#"{"version":2,"snapshots":[]}"#).expect("put");
    assert!(snapshots(&data, None).expect("read").is_empty());
}

#[test]
fn an_unknown_project_and_a_missing_database_read_empty() {
    let tmp = TempDir::new("delivery-store");
    let data = tmp.path("data");
    assert!(snapshots(&data, None).expect("no db").is_empty());
    record(&data, snapshot("octo/hello", "2026-W49", 100)).expect("record");
    assert!(snapshots(&data, Some("octo/none"))
        .expect("read")
        .is_empty());
}

#[test]
fn the_document_has_the_documented_shape() {
    let tmp = TempDir::new("delivery-store");
    let data = tmp.path("data");
    record(&data, snapshot("octo/hello", "2026-W49", 100)).expect("record");
    let text = store::doc(&data, DOC).expect("doc").expect("present");
    let value: serde_json::Value = serde_json::from_str(&text).expect("json");
    assert_eq!(value["version"], 1);
    let first = &value["snapshots"][0];
    assert_eq!(first["project"], "octo/hello");
    assert_eq!(first["config"]["state"], "valid");
    assert_eq!(first["metrics"]["prToMerge"]["count"], 0);
    assert_eq!(first["metrics"]["followUps"]["windowDays"], 14);
}
