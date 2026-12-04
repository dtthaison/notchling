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
