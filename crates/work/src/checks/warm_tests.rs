use super::*;

fn seen(row: &str, cwd: &str, size: u64) -> Seen {
    Seen {
        row: row.to_string(),
        cwd: cwd.to_string(),
        size,
        modified_ms: size as i64,
    }
}

#[test]
fn a_first_look_never_starts_a_run() {
    let mut watch = WarmWatch::default();
    assert_eq!(watch.step(&[seen("a", "/p", 10)], 0), Step::default());
    assert_eq!(
        watch.step(&[seen("a", "/p", 10)], QUIET_MS * 5),
        Step::default()
    );
}

#[test]
fn a_change_then_ten_quiet_seconds_starts_one_run() {
    let mut watch = WarmWatch::default();
    watch.step(&[seen("a", "/p", 10)], 0);
    let step = watch.step(&[seen("a", "/p", 20)], 1_000);
    assert_eq!(step.changed, vec!["/p".to_string()]);
    assert!(step.quiet.is_empty());
    assert!(watch
        .step(&[seen("a", "/p", 20)], 1_000 + QUIET_MS - 1)
        .quiet
        .is_empty());
    let step = watch.step(&[seen("a", "/p", 20)], 1_000 + QUIET_MS);
    assert_eq!(step.quiet, vec!["/p".to_string()]);
    assert!(watch
        .step(&[seen("a", "/p", 20)], 1_000 + QUIET_MS * 3)
        .quiet
        .is_empty());
}

#[test]
fn a_newer_change_restarts_the_quiet_time() {
    let mut watch = WarmWatch::default();
    watch.step(&[seen("a", "/p", 10)], 0);
    watch.step(&[seen("a", "/p", 20)], 1_000);
    watch.step(&[seen("a", "/p", 30)], 9_000);
    assert!(watch
        .step(&[seen("a", "/p", 30)], 1_000 + QUIET_MS)
        .quiet
        .is_empty());
    assert_eq!(
        watch.step(&[seen("a", "/p", 30)], 9_000 + QUIET_MS).quiet,
        vec!["/p".to_string()]
    );
}

#[test]
fn a_folder_still_changing_in_another_session_is_not_quiet() {
    let mut watch = WarmWatch::default();
    watch.step(&[seen("a", "/p", 10), seen("b", "/p", 10)], 0);
    watch.step(&[seen("a", "/p", 20), seen("b", "/p", 10)], 0);
    let step = watch.step(&[seen("a", "/p", 20), seen("b", "/p", 11)], QUIET_MS);
    assert!(step.quiet.is_empty(), "{step:?}");
    assert_eq!(step.changed, vec!["/p".to_string()]);
}

#[test]
fn gone_rows_are_dropped_and_the_watch_is_capped() {
    let mut watch = WarmWatch::default();
    let many: Vec<Seen> = (0..MAX_WATCHED + 10)
        .map(|i| seen(&format!("r{i}"), "/p", 1))
        .collect();
    watch.step(&many, 0);
    assert_eq!(watch.watched(), MAX_WATCHED);
    watch.step(&many[..3], 0);
    assert_eq!(watch.watched(), 3);
}

#[test]
fn only_a_finished_warm_run_of_the_same_tree_is_ready() {
    let found = |warm, same_tree, finished| {
        classify(Some(Found {
            warm,
            same_tree,
            finished,
        }))
    };
    assert_eq!(found(true, true, true), Event::Ready);
    assert_eq!(found(true, true, false), Event::Joined);
    assert_eq!(found(true, false, true), Event::Missed);
    assert_eq!(found(false, true, true), Event::Missed);
    assert_eq!(classify(None), Event::Missed);
    assert!(stale(Some("a"), Some("b")));
    assert!(!stale(Some("a"), Some("a")));
    assert!(!stale(None, Some("b")));
    assert!(!stale(Some("a"), None));
}

#[test]
fn the_hit_rate_is_hidden_below_the_minimum_stops() {
    let mut stats = WarmStats::default();
    for _ in 0..MIN_STOPS - 1 {
        stats.add(Event::Ready);
    }
    stats.add(Event::Started);
    stats.add(Event::Cancelled);
    assert_eq!(stats.hit_rate(), None);
    stats.add(Event::Missed);
    assert_eq!(stats.stops(), MIN_STOPS);
    assert_eq!(stats.hit_rate(), Some(80));
    stats.add(Event::Joined);
    assert_eq!(stats.hit_rate(), Some(66));
}

#[test]
fn the_store_keeps_numbers_per_project_and_survives_a_reopen() {
    let dir = std::env::temp_dir().join(format!("nl-warm-store-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = WarmStore::new(&dir);
    assert_eq!(store.stats("/p"), None);
    store.record("/p", Event::Started).unwrap();
    let stats = store.record("/p", Event::Ready).unwrap();
    assert_eq!((stats.started, stats.ready), (1, 1));
    store.record("/q", Event::Missed).unwrap();
    let again = WarmStore::new(&dir);
    assert_eq!(again.stats("/p"), Some(stats));
    assert_eq!(again.stats("/q").map(|s| s.missed), Some(1));
    std::fs::write(dir.join(FILE), b"not json").unwrap();
    assert!(again.record("/p", Event::Ready).is_err());
    assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), b"not json".to_vec());
    let _ = std::fs::remove_dir_all(&dir);
}
