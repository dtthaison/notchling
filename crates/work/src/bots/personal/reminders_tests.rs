use super::home_tests::temp_dir;
use super::reminders::{path, ReminderError, Reminders, MAX_PENDING, MAX_TEXT_CHARS};
use super::taint::RunMarks;

const MIN: i64 = 60_000;

#[test]
fn a_reminder_posts_once_at_its_time_and_never_again() {
    let data = temp_dir();
    let p = path(&data, "Personal", "assistant");
    let mut r = Reminders::open(p.clone());
    let row = r.add("Call the bank", 10 * MIN, MIN).expect("add");
    assert_eq!(r.next_at(), Some(10 * MIN));
    assert!(r.take_due(9 * MIN).expect("due").is_empty());
    let due = r.take_due(11 * MIN).expect("due");
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, row.id);
    assert!(r.take_due(12 * MIN).expect("due").is_empty());
    let again = Reminders::open(p);
    assert!(again.pending().is_empty());
    assert_eq!(again.rows()[0].posted, Some(11 * MIN));
}

#[test]
fn a_reminder_is_refused_in_the_past_too_long_or_over_the_cap() {
    let data = temp_dir();
    let mut r = Reminders::open(path(&data, "Personal", "assistant"));
    assert_eq!(r.add("x", 5, 10), Err(ReminderError::Past));
    assert_eq!(r.add("   ", 50, 10), Err(ReminderError::Empty));
    let long = "a".repeat(MAX_TEXT_CHARS + 1);
    assert_eq!(r.add(&long, 50, 10), Err(ReminderError::TooLong));
    for i in 0..MAX_PENDING {
        r.add(&format!("n{i}"), 100 + i as i64, 10).expect("add");
    }
    assert_eq!(r.add("one more", 500, 10), Err(ReminderError::Full));
}

#[test]
fn a_cancelled_reminder_never_posts() {
    let data = temp_dir();
    let mut r = Reminders::open(path(&data, "Personal", "assistant"));
    let row = r.add("Stretch", 20, 10).expect("add");
    r.cancel(&row.id, 15).expect("cancel");
    assert!(r.take_due(30).expect("due").is_empty());
    assert_eq!(r.cancel(&row.id, 16), Err(ReminderError::NotFound));
}

#[test]
fn an_older_reminder_without_marks_counts_as_both_and_a_clean_one_stays_clean() {
    let data = temp_dir();
    let p = path(&data, "Personal", "assistant");
    std::fs::create_dir_all(p.parent().expect("dir")).expect("dir");
    let older = r#"[{"id":"r1-1","text":"Call the bank","at":50,"created":1}]"#;
    std::fs::write(&p, older).expect("older file");
    let mut r = Reminders::open(p.clone());
    r.add("Stretch", 60, 10).expect("a clean one");
    let marks: Vec<RunMarks> = Reminders::open(p)
        .rows()
        .iter()
        .map(|row| RunMarks::from_marks(&row.marks))
        .collect();
    assert_eq!(marks, [RunMarks::GUARDED, RunMarks::default()]);
}
