use super::*;

fn entry(account: &str, at: f64, tokens: u64, cost: f64) -> Entry {
    Entry {
        at,
        account: account.into(),
        email: format!("{account}@x.com"),
        model: Some("sonnet".into()),
        session: Some("s1".into()),
        tokens: Some(tokens),
        cost_usd: Some(cost),
        ok: true,
        unknown: false,
    }
}

fn file(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-claude-log-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    path(&dir)
}

#[test]
fn the_first_job_of_an_account_each_day_says_so() {
    let file = file("first");
    let day = 1_800_000_000.0;
    assert!(append(&file, &entry("a", day, 10, 0.5)).unwrap());
    assert!(!append(&file, &entry("a", day + 60.0, 5, 0.25)).unwrap());
    assert!(append(&file, &entry("b", day + 90.0, 1, 0.1)).unwrap());
    assert!(append(&file, &entry("a", day + 86_400.0, 1, 0.1)).unwrap());
    assert_eq!(load(&file).len(), 4);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn costs_add_up_under_the_account_that_ran_them() {
    let file = file("totals");
    let day = 1_800_000_000.0;
    for e in [
        entry("a", day, 10, 0.5),
        entry("b", day, 7, 1.0),
        entry("a", day + 5.0, 5, 0.25),
    ] {
        append(&file, &e).unwrap();
    }
    let all = load(&file);
    assert_eq!(
        totals(&all, "a"),
        Totals {
            jobs: 2,
            tokens: 15,
            cost_usd: 0.75
        }
    );
    assert_eq!(totals(&all, "b").jobs, 1);
    assert_eq!(totals(&all, "c"), Totals::default());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn a_missing_or_damaged_log_reads_as_empty_lines_skipped() {
    let file = file("damaged");
    assert!(load(&file).is_empty());
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "not json\n").unwrap();
    append(&file, &entry("a", 1_800_000_000.0, 1, 0.1)).unwrap();
    assert_eq!(load(&file).len(), 1);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn the_day_is_the_local_day_not_the_utc_day() {
    let file = file("local");
    let utc_evening = 1_800_000_000.0 - (1_800_000_000.0 % 86_400.0) + 20.0 * 3600.0;
    let east = |_: f64| 5 * 3600_i64;
    assert_ne!(day_in(utc_evening, 0), day_in(utc_evening, 5 * 3600));
    assert!(append_in(&file, &entry("a", utc_evening, 1, 0.1), east).unwrap());
    assert!(!append_in(&file, &entry("a", utc_evening + 3600.0, 1, 0.1), east).unwrap());
    assert!(append_in(
        &file,
        &entry("a", utc_evening + 26.0 * 3600.0, 1, 0.1),
        east
    )
    .unwrap());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn an_append_does_not_read_the_log_again_but_a_deleted_log_starts_over() {
    let file = file("cache");
    let at = 1_800_000_000.0;
    assert!(append(&file, &entry("a", at, 1, 0.1)).unwrap());
    let before = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, format!("{before}{before}")).unwrap();
    assert!(!append(&file, &entry("a", at + 1.0, 1, 0.1)).unwrap());
    std::fs::remove_file(&file).unwrap();
    assert!(append(&file, &entry("a", at + 2.0, 1, 0.1)).unwrap());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn a_log_over_its_size_keeps_only_the_last_lines() {
    let file = file("rotate");
    for i in 0..20_u32 {
        append(
            &file,
            &entry("a", 1_800_000_000.0 + f64::from(i), u64::from(i), 0.0),
        )
        .unwrap();
    }
    assert!(!rotate(&file, u64::MAX, 5).unwrap());
    assert_eq!(load(&file).len(), 20);
    assert!(rotate(&file, 10, 5).unwrap());
    let kept = load(&file);
    assert_eq!(kept.len(), 5);
    assert_eq!(kept[0].tokens, Some(15));
    assert_eq!(kept[4].tokens, Some(19));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}
