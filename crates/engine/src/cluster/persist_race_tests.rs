use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{keep_aside, open_held, save_held, wipe};
use crate::cluster::held::HeldQueue;
use crate::sessions::testutil::TempDir;

fn race(mover: impl Fn(&std::path::Path, i64) + Send + 'static) -> Vec<String> {
    let tmp = TempDir::new("cluster-race");
    let dir = tmp.path("cluster");
    std::fs::create_dir_all(&dir).unwrap();
    save_held(&dir, &HeldQueue::default()).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let mut savers = Vec::new();
    for _ in 0..3 {
        let dir = dir.clone();
        let stop = stop.clone();
        savers.push(std::thread::spawn(move || {
            let mut errors = Vec::new();
            while !stop.load(Ordering::SeqCst) {
                if let Err(e) = save_held(&dir, &HeldQueue::default()) {
                    errors.push(e);
                }
            }
            errors
        }));
    }
    let until = Instant::now() + Duration::from_secs(3);
    let mut n = 0;
    while Instant::now() < until {
        n += 1;
        mover(&dir, n);
    }
    stop.store(true, Ordering::SeqCst);
    let mut errors: Vec<String> = savers.into_iter().flat_map(|s| s.join().unwrap()).collect();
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
    let wiper = {
        let dir = dir.clone();
        let closed = closed.clone();
        std::thread::spawn(move || {
            wipe(&dir).unwrap();
            closed.load(Ordering::SeqCst)
        })
    };
    std::thread::sleep(Duration::from_millis(200));
    closed.store(true, Ordering::SeqCst);
    drop(db);
    assert!(
        wiper.join().unwrap(),
        "wipe ran while a connection was open"
    );
}

#[test]
fn sql_errors_name_their_extended_code_and_io_ones_are_tried_once_more() {
    let short_read = rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(522),
        Some("disk I/O error".to_string()),
    );
    let text = crate::store::sql_text(short_read);
    assert_eq!(text, "disk I/O error (sqlite 522)");
    assert!(crate::store::io_failed(&text));
    assert!(!crate::store::io_failed("database is locked (sqlite 5)"));
    assert!(!crate::store::io_failed("disk I/O error"));
    let mut tries = 0;
    let done = crate::store::once_more_on_io(|| {
        tries += 1;
        if tries == 1 {
            Err(text.clone())
        } else {
            Ok(tries)
        }
    });
    assert_eq!(done, Ok(2));
    let mut tries = 0;
    let busy = crate::store::once_more_on_io(|| -> Result<(), String> {
        tries += 1;
        Err("database is locked (sqlite 5)".to_string())
    });
    assert!(busy.is_err());
    assert_eq!(tries, 1);
}
