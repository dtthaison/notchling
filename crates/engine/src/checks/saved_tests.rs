use super::*;

const NOW: i64 = 1_765_400_000_000;

fn temp(name: &str) -> PathBuf {
    let dir = crate::test_tmp::sweep_at_exit(
        std::env::temp_dir().join(format!("nl-checks-saved-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok();
    dir
}

fn at(days_ago: i64, tokens: u64) -> Sample {
    Sample {
        at_ms: NOW - days_ago * 86_400_000,
        tokens,
    }
}

fn history(ci: &[u64], gate: &[Sample]) -> History {
    History {
        ci_fixes: ci.iter().map(|t| at(30, *t)).collect(),
        gate_fixes: gate.to_vec(),
        ..Default::default()
    }
}

#[test]
fn no_history_shows_no_number() {
    assert_eq!(estimate(&History::default(), NOW), None);
    assert_eq!(estimate(&history(&[], &[at(1, 10_000)]), NOW), None);
    assert_eq!(
        estimate(&history(&[90_000, 80_000], &[at(1, 10_000)]), NOW),
        None
    );
}

#[test]
fn a_baseline_without_gate_fixes_this_week_shows_no_number() {
    let h = history(&[90_000, 80_000, 100_000], &[at(8, 10_000)]);
    assert_eq!(estimate(&h, NOW), None);
    let future = history(&[90_000, 80_000, 100_000], &[at(-1, 10_000)]);
    assert_eq!(estimate(&future, NOW), None);
}

#[test]
fn saved_is_the_median_minus_each_fix_turn() {
    let h = history(
        &[100_000, 80_000, 90_000, 300_000],
        &[at(1, 15_000), at(2, 5_000), at(3, 200_000)],
    );
    let e = estimate(&h, NOW).unwrap();
    assert_eq!(e.baseline, 95_000);
    assert_eq!(e.tokens, 80_000 + 90_000);
    assert_eq!(e.fixes, 3);
    assert!(e.estimate);
}

#[test]
fn medians_and_short_numbers() {
    assert_eq!(median(&[]), None);
    assert_eq!(median(&[5]), Some(5));
    assert_eq!(median(&[3, 1, 2]), Some(2));
    assert_eq!(median(&[4, 1, 3, 2]), Some(2));
    assert_eq!(median(&[u64::MAX, u64::MAX]), Some(u64::MAX));
    assert_eq!(short(950), "950");
    assert_eq!(short(120_400), "120k");
    assert_eq!(short(2_450_000), "2.5M");
}

#[test]
fn a_red_head_counts_once_per_project_across_restarts() {
    let dir = temp("ci");
    SavedStore::new(&dir)
        .record_ci("/p", "abc", at(1, 20))
        .unwrap();
    let store = SavedStore::new(&dir);
    store.record_ci("/p", "abc", at(0, 40)).unwrap();
    store.record_ci("/q", "abc", at(0, 30)).unwrap();
    assert_eq!(store.history("/p").ci_fixes, vec![at(1, 20)]);
    assert_eq!(store.history("/q").ci_fixes, vec![at(0, 30)]);
}

#[test]
fn the_store_keeps_the_newest_samples_per_project() {
    let dir = temp("store");
    let store = SavedStore::new(&dir);
    assert_eq!(store.history("/p"), History::default());
    for n in 0..(MAX_SAMPLES as u64 + 5) {
        store
            .record(
                "/p",
                Kind::CiFix,
                Sample {
                    at_ms: n as i64,
                    tokens: n,
                },
            )
            .unwrap();
    }
    store.record("/p", Kind::GateFix, at(0, 7)).unwrap();
    let h = SavedStore::new(&dir).history("/p");
    assert_eq!(h.ci_fixes.len(), MAX_SAMPLES);
    assert_eq!(h.ci_fixes[0].tokens, 5);
    assert_eq!(h.gate_fixes, vec![at(0, 7)]);
    assert_eq!(store.history("/other"), History::default());
}

#[test]
fn a_corrupt_file_is_kept_and_refuses_writes() {
    let dir = temp("corrupt");
    std::fs::create_dir_all(dir.join("checks")).unwrap();
    std::fs::write(dir.join(FILE), b"{not json").unwrap();
    let store = SavedStore::new(&dir);
    assert!(store.record("/p", Kind::GateFix, at(0, 1)).is_err());
    assert_eq!(std::fs::read(dir.join(FILE)).unwrap(), b"{not json");
    assert_eq!(store.history("/p"), History::default());
}
