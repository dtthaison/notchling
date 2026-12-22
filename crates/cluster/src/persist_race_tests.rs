use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{inject_io_fault, keep_aside, load, open_held, save, save_held, wipe};
use crate::held::HeldQueue;
use crate::state::{start, Command};
use crate::testkit::member;
use notchling_engine::db_gate;
use notchling_engine::sessions::testutil::TempDir;

const JOIN_WAIT: Duration = Duration::from_secs(30);

fn race(mover: impl Fn(&std::path::Path, i64) + Send + 'static) -> Vec<String> {
    let tmp = TempDir::new("cluster-race");
    let dir = tmp.path("cluster");
    std::fs::create_dir_all(&dir).unwrap();
    save_held(&dir, &HeldQueue::default()).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    const SAVERS: usize = 3;
    for _ in 0..SAVERS {
        let dir = dir.clone();
        let stop = stop.clone();
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut errors = Vec::new();
            while !stop.load(Ordering::SeqCst) {
                if let Err(e) = save_held(&dir, &HeldQueue::default()) {
                    errors.push(e);
                }
            }
            let _ = tx.send(errors);
        });
    }
    let until = Instant::now() + Duration::from_secs(3);
    let mut n = 0;
    while Instant::now() < until {
        n += 1;
        mover(&dir, n);
    }
    stop.store(true, Ordering::SeqCst);
    let joined = Instant::now() + JOIN_WAIT;
    let mut errors = Vec::new();
    for _ in 0..SAVERS {
        let left = joined.saturating_duration_since(Instant::now());
        errors.extend(rx.recv_timeout(left).expect("a saver never finished"));
    }
    errors.sort();
    errors.dedup();
    errors
}

#[test]
fn saves_racing_a_wipe_never_fail_with_a_disk_io_error() {
    let errors = race(|dir, _| wipe(dir).unwrap());
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn saves_racing_keep_aside_never_fail_with_a_disk_io_error() {
    let errors = race(|dir, n| keep_aside(dir, n).unwrap());
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn wipe_waits_for_a_live_connection_to_close() {
    let tmp = TempDir::new("cluster-gate");
    let dir = tmp.path("cluster");
    std::fs::create_dir_all(&dir).unwrap();
    let db = open_held(&dir, true).unwrap().unwrap();
    let closed = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    {
        let dir = dir.clone();
        let closed = closed.clone();
        std::thread::spawn(move || {
            let wiped = wipe(&dir);
            let _ = tx.send((wiped, closed.load(Ordering::SeqCst)));
        });
    }
    std::thread::sleep(Duration::from_millis(200));
    closed.store(true, Ordering::SeqCst);
    drop(db);
    let (wiped, after) = rx.recv_timeout(JOIN_WAIT).expect("wipe never returned");
    wiped.unwrap();
    assert!(after, "wipe ran while a connection was open");
}

#[test]
fn sql_errors_name_their_extended_code_and_io_ones_are_tried_once_more() {
    let short_read = rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(522),
        Some("disk I/O error".to_string()),
    );
    let text = notchling_engine::store::sql_text(short_read);
    assert_eq!(text, "disk I/O error (sqlite 522)");
    assert!(notchling_engine::store::io_failed(&text));
    assert!(!notchling_engine::store::io_failed(
        "database is locked (sqlite 5)"
    ));
    assert!(!notchling_engine::store::io_failed("disk I/O error"));
    let mut tries = 0;
    let done = notchling_engine::store::once_more_on_io(|| {
        tries += 1;
        if tries == 1 {
            Err(text.clone())
        } else {
            Ok(tries)
        }
    });
    assert_eq!(done, Ok(2));
    let mut tries = 0;
    let busy = notchling_engine::store::once_more_on_io(|| -> Result<(), String> {
        tries += 1;
        Err("database is locked (sqlite 5)".to_string())
    });
    assert!(busy.is_err());
    assert_eq!(tries, 1);
}

fn created() -> (crate::state::JournalEntry, Vec<crate::state::Change>) {
    let (_, entry, changes) = start(
        Command::Create {
            id: "c1".to_string(),
            name: "home".to_string(),
            home: member("m5", "macos", true),
        },
        1,
    )
    .expect("create");
    (entry, changes)
}

#[test]
fn an_io_error_inside_apply_is_named_and_tried_once_more() {
    let tmp = TempDir::new("cluster-apply-io");
    let dir = tmp.path("cluster");
    let (entry, changes) = created();
    inject_io_fault("apply");
    save(&dir, &entry, &changes).expect("the second try saves");
    assert_eq!(load(&dir).unwrap().expect("state").name, "home");
    inject_io_fault("apply");
    inject_io_fault("apply");
    let (later, _) = created();
    let mut later = later;
    later.seq += 1;
    let err = save(&dir, &later, &changes).unwrap_err();
    assert!(err.ends_with("(sqlite 778)"), "{err}");
}

#[test]
fn a_retry_after_a_committed_save_counts_as_saved() {
    let tmp = TempDir::new("cluster-committed-io");
    let dir = tmp.path("cluster");
    let (entry, changes) = created();
    inject_io_fault("committed");
    save(&dir, &entry, &changes).expect("the committed save stands");
    assert_eq!(load(&dir).unwrap().expect("state").seq, entry.seq);
    let err = save(&dir, &entry, &changes).unwrap_err();
    assert!(err.contains("is not after"), "{err}");
}

#[test]
fn one_folder_has_one_gate_by_any_spelling() {
    let tmp = TempDir::new("cluster-gate-key");
    let dir = tmp.path("cluster");
    std::fs::create_dir_all(&dir).unwrap();
    let real = std::fs::canonicalize(&dir).unwrap();
    assert!(db_gate::same_gate(&dir, &real));
    assert!(db_gate::same_gate(&dir.join("."), &dir));
}
