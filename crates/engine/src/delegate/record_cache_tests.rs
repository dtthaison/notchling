use super::*;
use crate::delegate::options::Tool;
use crate::delegate::record::{write, Delegation, End};
use crate::delegate::test_support::scratch;
use std::time::{Duration, SystemTime};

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
        commands: Vec::new(),
        map: false,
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

fn later() -> SystemTime {
    SystemTime::now() + Duration::from_secs(5)
}

#[test]
fn a_settled_folder_is_read_without_statting_a_file() {
    let dir = scratch("cache-settled");
    for n in 0..30 {
        write(&dir, &job(n)).unwrap();
    }
    let cache = Mutex::new(RecordCache::default());
    let first = read_cached_at(&cache, &dir, later());
    assert_eq!(locked(&cache).statted_in(&dir), 30);
    for _ in 0..3 {
        assert!(Arc::ptr_eq(&first, &read_cached(&cache, &dir)));
    }
    assert_eq!(locked(&cache).statted_in(&dir), 30);
}

#[test]
fn a_folder_changed_a_moment_ago_is_listed_again() {
    let dir = scratch("cache-fresh");
    write(&dir, &job(1)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    read_cached_at(&cache, &dir, SystemTime::now());
    read_cached_at(&cache, &dir, SystemTime::now());
    assert_eq!(locked(&cache).statted_in(&dir), 2);
}

#[test]
fn a_new_a_replaced_and_a_removed_file_are_seen_at_once_in_a_settled_folder() {
    let dir = scratch("cache-settled-moves");
    write(&dir, &job(1)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    assert_eq!(read_cached_at(&cache, &dir, later()).len(), 1);
    std::thread::sleep(Duration::from_millis(50));
    write(&dir, &job(2)).unwrap();
    assert_eq!(read_cached_at(&cache, &dir, later()).len(), 2);
    std::thread::sleep(Duration::from_millis(50));
    let mut done = job(2);
    done.ended = Some(2_000.0);
    done.outcome = Some(End::Ok);
    write(&dir, &done).unwrap();
    assert_eq!(
        read_cached_at(&cache, &dir, later())[1].outcome,
        Some(End::Ok)
    );
    std::thread::sleep(Duration::from_millis(50));
    std::fs::remove_file(dir.join(job(1).file_name())).unwrap();
    assert_eq!(read_cached(&cache, &dir).len(), 1);
}

#[cfg(unix)]
#[test]
fn a_second_write_at_the_same_moment_is_seen() {
    let dir = scratch("cache-same-moment");
    write(&dir, &job(1)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    let moment = std::fs::metadata(&dir).unwrap().modified().unwrap();
    assert_eq!(read_cached_at(&cache, &dir, moment).len(), 1);
    write(&dir, &job(2)).unwrap();
    std::fs::File::open(&dir)
        .unwrap()
        .set_modified(moment)
        .unwrap();
    assert_eq!(read_cached_at(&cache, &dir, moment).len(), 2);
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_listed_keeps_the_last_list() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("cache-unlisted");
    write(&dir, &job(1)).unwrap();
    write(&dir, &job(2)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    assert_eq!(read_cached_at(&cache, &dir, SystemTime::now()).len(), 2);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let denied = std::fs::read_dir(&dir).is_err();
    let unlisted = read_cached_at(&cache, &dir, later());
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(unlisted.len(), 2, "denied: {denied}");
    write(&dir, &job(3)).unwrap();
    assert_eq!(read_cached(&cache, &dir).len(), 3);
}

#[cfg(unix)]
#[test]
fn a_record_that_cannot_be_statted_keeps_the_last_list_and_is_looked_at_again() {
    let dir = scratch("cache-unstatted");
    write(&dir, &job(1)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    assert_eq!(read_cached(&cache, &dir).len(), 1);
    let path = dir.join(job(1).file_name());
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&path, &path).unwrap();
    assert_eq!(read_cached_at(&cache, &dir, later()).len(), 1);
    std::fs::remove_file(&path).unwrap();
    assert!(read_cached(&cache, &dir).is_empty());
}

#[cfg(unix)]
#[test]
fn an_unopenable_change_still_leaves_a_list_for_a_failed_listing() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("cache-held");
    write(&dir, &job(1)).unwrap();
    write(&dir, &job(2)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    assert_eq!(read_cached(&cache, &dir).len(), 2);
    let mut done = job(1);
    done.ended = Some(2_000.0);
    write(&dir, &done).unwrap();
    let path = dir.join(done.file_name());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(read_cached_at(&cache, &dir, later()).len(), 2);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let denied = std::fs::read_dir(&dir).is_err();
    let unlisted = read_cached_at(&cache, &dir, later());
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(unlisted.len(), 2, "denied: {denied}");
    let now = read_cached_at(&cache, &dir, later());
    assert!(now.iter().any(|r| r.ended == Some(2_000.0)));
}

#[cfg(unix)]
#[test]
fn one_record_that_cannot_be_statted_does_not_freeze_the_others() {
    let dir = scratch("cache-one-stuck");
    write(&dir, &job(1)).unwrap();
    write(&dir, &job(2)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    assert_eq!(read_cached(&cache, &dir).len(), 2);
    let path = dir.join(job(1).file_name());
    std::fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&path, &path).unwrap();
    let mut done = job(2);
    done.ended = Some(2_000.0);
    write(&dir, &done).unwrap();
    write(&dir, &job(3)).unwrap();
    let now = read_cached_at(&cache, &dir, later());
    assert_eq!(now.len(), 3, "the stuck one keeps its last entry");
    assert!(now.iter().any(|r| r.session == job(1).session));
    assert!(now.iter().any(|r| r.ended == Some(2_000.0)));
    std::fs::remove_file(dir.join(job(3).file_name())).unwrap();
    assert_eq!(read_cached_at(&cache, &dir, later()).len(), 2);
}

#[test]
fn a_missing_folder_is_empty() {
    let dir = scratch("cache-missing").join("none");
    let cache = Mutex::new(RecordCache::default());
    assert!(read_cached(&cache, &dir).is_empty());
}

#[cfg(unix)]
#[test]
fn a_file_that_could_not_be_opened_is_tried_again() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("cache-denied");
    let record = job(1);
    write(&dir, &record).unwrap();
    let path = dir.join(record.file_name());
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    let denied = std::fs::read(&path).is_err();
    let first = read_cached(&cache, &dir);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let second = read_cached(&cache, &dir);
    assert_eq!(second.len(), 1);
    if denied {
        assert!(first.is_empty());
    }
}

#[cfg(unix)]
#[test]
fn a_link_follows_its_target_when_that_changes() {
    let dir = scratch("cache-link");
    let elsewhere = scratch("cache-link-target");
    let record = job(1);
    write(&elsewhere, &record).unwrap();
    std::os::unix::fs::symlink(
        elsewhere.join(record.file_name()),
        dir.join(record.file_name()),
    )
    .unwrap();
    let cache = Mutex::new(RecordCache::default());
    assert_eq!(read_cached(&cache, &dir)[0].outcome, None);
    let mut done = record.clone();
    done.ended = Some(2_000.0);
    done.outcome = Some(End::Ok);
    write(&elsewhere, &done).unwrap();
    assert_eq!(read_cached(&cache, &dir)[0].outcome, Some(End::Ok));
}

#[test]
fn threads_reading_two_folders_each_see_all_their_records() {
    let a = scratch("cache-threads-a");
    let b = scratch("cache-threads-b");
    for n in 0..50 {
        write(&a, &job(n)).unwrap();
        write(&b, &job(n + 100)).unwrap();
    }
    let cache = Arc::new(Mutex::new(RecordCache::default()));
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let cache = cache.clone();
            let dir = if i % 2 == 0 { a.clone() } else { b.clone() };
            std::thread::spawn(move || (0..20).all(|_| read_cached(&cache, &dir).len() == 50))
        })
        .collect();
    for handle in handles {
        assert!(handle.join().unwrap());
    }
}

#[test]
fn the_cache_holds_no_second_copy_of_the_list() {
    let dir = scratch("cache-one-copy");
    write(&dir, &job(1)).unwrap();
    write(&dir, &job(2)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    let first = read_cached_at(&cache, &dir, later());
    assert_eq!(Arc::strong_count(&first), 2);
    drop(first);
    write(&dir, &job(3)).unwrap();
    let grown = read_listed(&cache, &dir);
    assert_eq!(grown.list.len(), 3);
    assert_eq!(Arc::strong_count(&grown.list), 2);
    assert_eq!(locked(&cache).parsed_in(&dir), 3);
}

#[test]
fn a_list_still_held_is_left_as_it_was_when_the_folder_changes() {
    let dir = scratch("cache-held-list");
    write(&dir, &job(1)).unwrap();
    write(&dir, &job(2)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    let first = read_listed(&cache, &dir).list;
    std::fs::remove_file(dir.join(job(1).file_name())).unwrap();
    write(&dir, &job(3)).unwrap();
    let second = read_listed(&cache, &dir).list;
    let sessions = |list: &[Delegation]| {
        list.iter()
            .filter_map(|r| r.session.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(sessions(&first), ["s00001", "s00002"]);
    assert_eq!(sessions(&second), ["s00002", "s00003"]);
    assert_eq!(locked(&cache).parsed_in(&dir), 3);
}

#[test]
fn a_listed_read_sees_a_record_rewritten_in_place_in_a_settled_folder() {
    let dir = scratch("cache-in-place");
    write(&dir, &job(1)).unwrap();
    let cache = Mutex::new(RecordCache::default());
    assert_eq!(read_cached_at(&cache, &dir, later())[0].outcome, None);
    let mut done = job(1);
    done.ended = Some(2_000.0);
    done.outcome = Some(End::Ok);
    let text = serde_json::to_vec(&done).unwrap();
    std::fs::write(dir.join(done.file_name()), text).unwrap();

    let listed = read_listed(&cache, &dir);
    assert_eq!(listed.list[0].outcome, Some(End::Ok));
    assert!(!listed.unread);
    let again = read_listed(&cache, &dir);
    assert!(Arc::ptr_eq(&listed.list, &again.list));
    assert_eq!(locked(&cache).parsed_in(&dir), 2);
}

#[test]
fn a_listed_read_says_when_a_record_cannot_be_read() {
    let dir = scratch("cache-unread");
    let cache = Mutex::new(RecordCache::default());
    assert!(!read_listed(&cache, &dir.join("missing")).unread);
    write(&dir, &job(1)).unwrap();
    assert!(!read_listed(&cache, &dir).unread);

    std::fs::write(dir.join("torn.json"), "{").unwrap();
    for _ in 0..2 {
        let listed = read_listed(&cache, &dir);
        assert!(listed.unread);
        assert_eq!(listed.list.len(), 1);
    }
    std::fs::remove_file(dir.join("torn.json")).unwrap();
    assert!(!read_listed(&cache, &dir).unread);

    let mut newer = job(2);
    newer.version = Delegation::VERSION + 1;
    write(&dir, &newer).unwrap();
    assert!(read_listed(&cache, &dir).unread);
}

#[cfg(unix)]
#[test]
fn a_listed_read_says_when_a_link_leads_nowhere() {
    let dir = scratch("cache-dangling");
    write(&dir, &job(1)).unwrap();
    std::os::unix::fs::symlink(dir.join("gone"), dir.join("lost.json")).unwrap();
    let cache = Mutex::new(RecordCache::default());
    let listed = read_listed(&cache, &dir);
    assert!(listed.unread);
    assert_eq!(listed.list.len(), 1);
}
