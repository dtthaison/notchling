use super::*;
use crate::catalog::Catalog;
use crate::cost::cache::CACHE_DOC;
use crate::cost::tracker::{Root, CLAUDE_CODE};
use crate::sessions::testutil::TempDir;
use crate::store;
use std::cell::Cell;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};

const NOW: f64 = 1_798_266_000.0;
const EACH: f64 = 20.0;
const DAY_BEFORE_ENDS: f64 = 1_797_724_800.0;

thread_local!(static BROKEN: Cell<bool> = const { Cell::new(false) });

fn breaking_zone(ts: f64) -> i64 {
    assert!(
        !BROKEN.get() || ts >= DAY_BEFORE_ENDS,
        "a scan that stops half way"
    );
    0
}

fn line(id: &str) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"2026-12-20T12:00:00.000Z","requestId":"r","message":{{"id":"{id}","model":"claude-opus-5-5","usage":{{"output_tokens":1000000}}}}}}"#
    ) + "\n"
}

fn said(tmp: &TempDir, file: &str, ids: &[&str]) {
    let path = tmp.path("projects/-tmp-demo").join(file);
    std::fs::create_dir_all(tmp.path("projects/-tmp-demo")).unwrap();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for id in ids {
        file.write_all(line(id).as_bytes()).unwrap();
    }
}

fn tracker_in(tmp: &TempDir, data: Option<&str>) -> Tracker {
    Tracker::new(
        vec![Root {
            dir: tmp.path("projects"),
            channel: CLAUDE_CODE,
        }],
        data.map(|d| tmp.path(d)),
        None,
        Arc::new(Catalog::built_in()),
    )
}

fn tracker(tmp: &TempDir) -> Tracker {
    tracker_in(tmp, Some("data"))
}

fn messages(tracker: &Tracker) -> f64 {
    tracker.ranged(NOW).overall[&Window::All].month / EACH
}

fn sql(tmp: &TempDir, statement: &str) {
    store::open(&tmp.path("data"))
        .unwrap()
        .execute_batch(statement)
        .unwrap();
}

#[test]
fn a_dropped_count_comes_back_without_counting_twice_or_missing_one() {
    let tmp = TempDir::new("cost-release");
    said(&tmp, "a.jsonl", &["m1", "m2"]);
    let mut t = tracker(&tmp);
    t.refresh(NOW);
    said(&tmp, "a.jsonl", &["m3"]);
    t.refresh(NOW + 10.0);
    assert_eq!(t.keys_held(), 3);

    assert!(t.release(NOW + 20.0));
    assert_eq!(t.keys_held(), 0);
    assert!(!t.loaded());

    said(&tmp, "b.jsonl", &["m1", "m3", "m4"]);
    said(&tmp, "a.jsonl", &["m5"]);
    t.refresh(NOW + 700.0);
    assert_eq!(messages(&t), 5.0);
    assert_eq!(t.keys_held(), 5);
}

#[test]
fn a_count_whose_save_failed_is_kept_until_a_save_works() {
    let tmp = TempDir::new("cost-release-unsaved");
    said(&tmp, "a.jsonl", &["m1"]);
    let mut t = tracker(&tmp);
    t.refresh(NOW);
    sql(
        &tmp,
        "CREATE TRIGGER no_update BEFORE UPDATE ON docs BEGIN SELECT RAISE(ABORT, 'no'); END;
         CREATE TRIGGER no_insert BEFORE INSERT ON docs BEGIN SELECT RAISE(ABORT, 'no'); END;",
    );
    said(&tmp, "a.jsonl", &["m2"]);
    t.refresh(NOW + 10.0);

    assert!(!t.release(NOW + 700.0));
    assert!(t.loaded());
    assert_eq!(messages(&t), 2.0);

    sql(&tmp, "DROP TRIGGER no_update; DROP TRIGGER no_insert;");
    assert!(
        !t.release(NOW + 710.0),
        "a failed save isn't tried at every tick"
    );
    assert!(t.release(NOW + 1_100.0));
    std::fs::remove_dir_all(tmp.path("projects")).unwrap();
    t.refresh(NOW + 1_200.0);
    assert_eq!(messages(&t), 2.0, "both came from the saved count");
}

#[test]
fn a_count_that_cannot_be_read_back_is_not_written_over() {
    let tmp = TempDir::new("cost-release-unread");
    said(&tmp, "a.jsonl", &["m1", "m2"]);
    let mut t = tracker(&tmp);
    t.refresh(NOW);
    assert!(t.release(NOW + 700.0));
    let saved = store::doc(&tmp.path("data"), CACHE_DOC).unwrap().unwrap();
    sql(
        &tmp,
        &format!("UPDATE docs SET value = CAST(value AS BLOB) WHERE name = '{CACHE_DOC}';"),
    );
    std::fs::remove_dir_all(tmp.path("projects")).unwrap();
    said(&tmp, "b.jsonl", &["m3"]);

    t.refresh(NOW + 800.0);
    assert!(!t.loaded());
    t.save_now(NOW + 2_000.0);

    store::put_doc(&tmp.path("data"), CACHE_DOC, &saved).unwrap();
    t.refresh(NOW + 2_100.0);
    assert_eq!(messages(&t), 3.0);
}

#[test]
fn a_count_that_cannot_be_read_at_the_start_is_not_written_over() {
    let tmp = TempDir::new("cost-first-unread");
    said(&tmp, "a.jsonl", &["m1", "m2"]);
    tracker(&tmp).refresh(NOW);
    let saved = store::doc(&tmp.path("data"), CACHE_DOC).unwrap().unwrap();
    sql(
        &tmp,
        &format!("UPDATE docs SET value = CAST(value AS BLOB) WHERE name = '{CACHE_DOC}';"),
    );
    std::fs::remove_dir_all(tmp.path("projects")).unwrap();
    said(&tmp, "b.jsonl", &["m3"]);

    let mut t = tracker(&tmp);
    t.refresh(NOW + 10.0);
    assert!(!t.loaded());
    t.save_now(NOW + 20.0);
    assert!(
        store::doc(&tmp.path("data"), CACHE_DOC).is_err(),
        "the saved count was written over"
    );

    store::put_doc(&tmp.path("data"), CACHE_DOC, &saved).unwrap();
    t.refresh(NOW + 30.0);
    assert_eq!(messages(&t), 3.0);
}

#[test]
fn a_count_with_nowhere_to_be_saved_is_never_dropped() {
    let tmp = TempDir::new("cost-release-nowhere");
    said(&tmp, "a.jsonl", &["m1"]);
    let mut t = tracker_in(&tmp, None);
    t.refresh(NOW);
    assert!(!t.release(NOW + 700.0));
    assert_eq!(t.keys_held(), 1);
}

#[test]
fn the_count_is_dropped_ten_minutes_after_the_last_summary_was_asked_for() {
    let tmp = TempDir::new("cost-idle");
    said(&tmp, "a.jsonl", &["m1"]);
    let service = CostService::new(tracker(&tmp));
    service.refresh(NOW);
    service.request(NOW);
    assert_eq!(service.keys_held(), 1);

    assert!(!service.release_idle(NOW + IDLE_RELEASE - 1.0));
    service.refresh(NOW + 300.0);
    service.request(NOW + 300.0);
    assert!(!service.release_idle(NOW + IDLE_RELEASE));
    assert!(service.release_idle(NOW + 300.0 + IDLE_RELEASE));

    assert_eq!(service.keys_held(), 0);
    let shown = service.snapshot();
    assert_eq!(shown.summary(Window::All).map(|s| s.month), Some(EACH));
    said(&tmp, "a.jsonl", &["m2"]);
    service.refresh(NOW + 2_000.0);
    assert_eq!(service.keys_held(), 2);
    let shown = service.snapshot();
    assert_eq!(
        shown.summary(Window::All).map(|s| s.month),
        Some(2.0 * EACH)
    );
}

#[test]
fn a_drop_waits_for_a_scan_to_end() {
    let tmp = TempDir::new("cost-idle-scan");
    said(&tmp, "a.jsonl", &["m1"]);
    let service = CostService::new(tracker(&tmp));
    service.refresh(NOW);
    service.request(NOW);
    let scan = lock(&service.tracker);
    assert!(!service.release_idle(NOW + IDLE_RELEASE));
    drop(scan);
    assert!(service.release_idle(NOW + IDLE_RELEASE));
}

#[test]
fn a_scan_that_stopped_half_way_neither_keeps_the_count_for_good_nor_loses_from_it() {
    let tmp = TempDir::new("cost-idle-poisoned");
    said(&tmp, "a.jsonl", &["m1"]);
    let service = CostService::new(tracker(&tmp).with_zone(breaking_zone));
    service.refresh(NOW);
    service.request(NOW);
    said(&tmp, "a.jsonl", &["m2"]);
    let older = line("m3").replace("2026-12-20", "2026-12-19");
    std::fs::OpenOptions::new()
        .append(true)
        .open(tmp.path("projects/-tmp-demo/a.jsonl"))
        .unwrap()
        .write_all(older.as_bytes())
        .unwrap();
    BROKEN.set(true);
    let scan = catch_unwind(AssertUnwindSafe(|| service.refresh(NOW + 10.0)));
    BROKEN.set(false);
    assert!(scan.is_err());

    assert!(service.release_idle(NOW + IDLE_RELEASE));
    service.refresh(NOW + 700.0);
    let shown = service.snapshot();
    assert_eq!(
        shown.summary(Window::All).map(|s| s.month),
        Some(3.0 * EACH)
    );
}

#[test]
fn a_summary_that_cannot_load_the_count_keeps_the_last_numbers() {
    let tmp = TempDir::new("cost-idle-unread");
    said(&tmp, "a.jsonl", &["m1"]);
    let service = CostService::new(tracker(&tmp));
    service.refresh(NOW);
    service.request(NOW);
    assert!(service.release_idle(NOW + IDLE_RELEASE));
    sql(
        &tmp,
        &format!("UPDATE docs SET value = CAST(value AS BLOB) WHERE name = '{CACHE_DOC}';"),
    );

    service.refresh(NOW + 700.0);

    let shown = service.snapshot();
    assert_eq!(shown.scanned, Some(NOW));
    assert_eq!(shown.summary(Window::All).map(|s| s.month), Some(EACH));
}
