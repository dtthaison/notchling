use super::home_tests::{installed, load, temp_dir};
use super::journal::{append, day_of, days, prune, read_day, valid_day, Step, DAY_MS};

fn step(at: i64, label: &str) -> Step {
    Step {
        at,
        run: "t1".into(),
        trigger: "message".into(),
        step: "answered".into(),
        label: label.into(),
    }
}

#[test]
fn days_are_utc_dates() {
    assert_eq!(day_of(0), "1970-01-01");
    assert_eq!(day_of(1_765_238_400_000), "2025-12-09");
    assert_eq!(day_of(951_782_400_000), "2000-02-29");
    assert_eq!(day_of(-1), "1969-12-31");
}

#[test]
fn steps_go_to_their_day_with_a_short_masked_label() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "Personal", "assistant").expect("load");
    let token = format!("ghp_{}", "A1b2C3d4E5f6G7h8I9j0K1l2M3n4O5p6Q7r8");
    append(&home, &step(1_765_238_400_000, &format!("key {token}"))).expect("append");
    append(&home, &step(1_765_238_400_000 + 10, &"x".repeat(500))).expect("append");
    let day = read_day(&home, "2025-12-09");
    assert_eq!(day.len(), 2);
    assert!(!day[0].label.contains(&token));
    assert_eq!(day[1].label.chars().count(), 80);
    assert!(read_day(&home, "../../bot").is_empty());
    assert!(!home.writable(&home.root().join("memory/journal/2025-12-09.jsonl")));
}

#[test]
fn old_days_are_pruned() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "Personal", "assistant").expect("load");
    let now = 1_765_238_400_000;
    append(&home, &step(now - 100 * DAY_MS, "old")).expect("append");
    append(&home, &step(now, "new")).expect("append");
    assert_eq!(prune(&home, now, 90).expect("prune"), 1);
    assert_eq!(read_day(&home, &day_of(now)).len(), 1);
}

#[test]
fn days_on_disk_are_listed_newest_first_and_bad_names_are_left_out() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "Personal", "assistant").expect("load");
    assert!(days(&home).is_empty());
    let now = 1_765_238_400_000;
    append(&home, &step(now - 2 * DAY_MS, "a")).expect("append");
    append(&home, &step(now, "b")).expect("append");
    std::fs::write(super::journal::dir(&home).join("notes.jsonl"), "").expect("write");
    assert_eq!(days(&home), vec!["2025-12-09", "2025-12-07"]);
    assert!(valid_day("2025-12-09"));
    assert!(!valid_day("2025-12-9"));
    assert!(!valid_day("20251209xx"));
}
