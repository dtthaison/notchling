use super::*;
use crate::delegate::options::Tool;
use crate::delegate::record::{write, Delegation, End};
use crate::delegate::test_support::scratch;
use std::time::Duration;

fn job(n: usize) -> Delegation {
    let options = crate::delegate::options::Options {
        tool: Tool::Codex,
        prompt: format!("job {n}"),
        model: None,
        effort: None,
        folder: "/w".into(),
        out: None,
        write: false,
        session: None,
        timeout: Duration::from_secs(30),
    };
    let mut record = Delegation::new("parent", "/w", &options, 1_000.0 + n as f64, 1);
    record.session = Some(format!("s{n:05}"));
    record
}

#[test]
fn an_unchanged_folder_parses_nothing_the_second_time() {
    let dir = scratch("cache-same");
    for n in 0..2_000 {
        write(&dir, &job(n)).unwrap();
    }
    let cache = Mutex::new(RecordCache::default());
    let first = read_cached(&cache, &dir);
    assert_eq!(first.len(), 2_000);
    assert_eq!(locked(&cache).parsed_in(&dir), 2_000);
    let second = read_cached(&cache, &dir);
    assert_eq!(second.len(), 2_000);
    assert_eq!(locked(&cache).parsed_in(&dir), 2_000);
    assert!(Arc::ptr_eq(&first, &second));
    assert!(first.windows(2).all(|w| w[0].started <= w[1].started));
}

#[test]
fn a_new_a_changed_and_a_removed_file_are_the_only_ones_that_move() {
    let dir = scratch("cache-moves");
    for n in 0..20 {
        write(&dir, &job(n)).unwrap();
    }
    let cache = Mutex::new(RecordCache::default());
    assert_eq!(read_cached(&cache, &dir).len(), 20);
    write(&dir, &job(20)).unwrap();
    let mut done = job(3);
    done.ended = Some(2_000.0);
    done.outcome = Some(End::Failed);
    write(&dir, &done).unwrap();
    std::fs::remove_file(dir.join(job(5).file_name())).unwrap();
    let now = read_cached(&cache, &dir);
    assert_eq!(now.len(), 20);
    assert_eq!(locked(&cache).parsed_in(&dir), 22);
    assert!(now.iter().all(|r| r.session != job(5).session));
    let changed = now.iter().find(|r| r.session == job(3).session).unwrap();
    assert_eq!(changed.outcome, Some(End::Failed));
    assert!(now.iter().any(|r| r.session == job(20).session));
}

#[test]
fn a_file_that_does_not_parse_is_left_out_and_not_parsed_again() {
    let dir = scratch("cache-bad");
    write(&dir, &job(1)).unwrap();
    std::fs::write(dir.join("broken.json"), b"{").unwrap();
    std::fs::write(dir.join("note.txt"), b"x").unwrap();
    let cache = Mutex::new(RecordCache::default());
    assert_eq!(read_cached(&cache, &dir).len(), 1);
    assert_eq!(read_cached(&cache, &dir).len(), 1);
    assert_eq!(locked(&cache).parsed_in(&dir), 2);
}

#[test]
fn a_missing_folder_is_empty() {
    let dir = scratch("cache-missing").join("none");
    let cache = Mutex::new(RecordCache::default());
    assert!(read_cached(&cache, &dir).is_empty());
}
