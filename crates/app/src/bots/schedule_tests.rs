use notchling_engine::bots::trigger::civil_to_ms;
use serde_json::json;

use super::schedule::{cron_line, next_line, row_of, skip_word};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

fn at(day: i64, hour: i64, minute: i64) -> i64 {
    civil_to_ms(2026, 12, day, hour, minute, 0)
}

#[test]
fn common_cron_times_are_local_and_other_schedules_keep_their_zone() {
    assert_eq!(cron_line("0 * * * *", "UTC", 7 * 3600), "Every hour at :00");
    assert_eq!(cron_line("15 * * * *", "UTC+05:30", 0), "Every hour at :45");
    assert_eq!(cron_line("*/5 * * * *", "UTC", 7 * 3600), "Every 5 min");
    assert_eq!(cron_line("*/7 * * * *", "UTC", 0), "*/7 * * * * (UTC)");
    assert_eq!(
        cron_line("0 9 * * 1-5", "UTC", 7 * 3600),
        "Weekdays at 16:00"
    );
    assert_eq!(
        cron_line("30 9 * * MON-FRI", "UTC+05:30", 0),
        "Weekdays at 04:00"
    );
    assert_eq!(cron_line("0 9 1 * *", "UTC+02", 0), "0 9 1 * * (UTC+02)");
    assert_eq!(
        cron_line("0 23 * * 1-5", "UTC", 7 * 3600),
        "0 23 * * 1-5 (UTC)"
    );
}

#[test]
fn next_run_uses_local_dates_and_rounds_up_minutes() {
    let local = |_| 7 * 3600;
    let now = at(3, 15, 0);
    assert_eq!(
        next_line(now, now + 41 * MINUTE + 1000, &local),
        "In 42 min"
    );
    assert_eq!(next_line(now, now + HOUR, &local), "Today at 23:00");
    assert_eq!(next_line(now, at(4, 2, 0), &local), "Tomorrow at 09:00");
    assert_eq!(next_line(now, at(7, 2, 0), &local), "On Dec 7 at 09:00");
    assert_eq!(next_line(now, now, &local), "Due now");
    let changing = |ms| if ms == now { 3600 } else { 7200 };
    assert_eq!(next_line(now, at(4, 2, 0), &changing), "Tomorrow at 04:00");
}

#[test]
fn skip_reasons_use_words_and_keep_future_reasons() {
    for (why, expected) in [
        ("five_hour", "the 5-hour limit is at or over 60%"),
        ("weekly", "the weekly limit is at or over 70%"),
        ("held", "the trigger is on hold"),
        ("overlap", "a previous run is still running"),
        ("no_reading", "no limit reading is available"),
        ("unusable", "the limit reading is unusable"),
        ("new_reason", "new_reason"),
    ] {
        assert_eq!(skip_word(why), expected);
    }
}

#[test]
fn each_trigger_shows_its_latest_run_or_skip_and_its_own_recipe() {
    let mut wire = json!({
        "recipe": "review_heads", "on": true,
        "when": {"kind": "cron", "expr": "0 * * * *", "tz": "UTC"},
        "nextMs": at(3, 11, 0),
        "lastRun": {"startedMs": at(3, 9, 0), "outcome": "pass"},
        "lastSkipMs": at(3, 10, 0), "lastSkipWhy": "five_hour",
    });
    let now = at(3, 10, 18);
    let row = row_of(&wire, now, |_| 0).expect("review schedule");
    assert_eq!(row.recipe, "Reviews new commits on open pull requests");
    assert_eq!(row.when, "Every hour at :00");
    assert_eq!(row.next.as_deref(), Some("In 42 min"));
    assert_eq!(
        row.last.as_deref(),
        Some("Skipped at 10:00: the 5-hour limit is at or over 60%")
    );

    wire["recipe"] = json!("unknown_recipe");
    wire["on"] = json!(false);
    wire["lastRun"]["startedMs"] = json!(at(3, 10, 10));
    let row = row_of(&wire, now, |_| 0).expect("disabled trigger");
    assert_eq!(row.recipe, "unknown_recipe");
    assert_eq!(row.next.as_deref(), Some("Off"));
    assert_eq!(row.last.as_deref(), Some("Passed at 10:10"));
}

#[test]
fn one_off_event_and_manual_triggers_have_schedule_text() {
    let row = |when| {
        row_of(
            &json!({"recipe": "review_digest", "on": true, "when": when}),
            at(3, 15, 0),
            |_| 3600,
        )
        .expect("schedule")
    };
    let once = row(json!({"kind": "at", "at": at(4, 8, 0)}));
    assert_eq!(once.recipe, "Sends the findings to the Inbox");
    assert_eq!(once.when, "Once on Dec 4 at 09:00");
    assert_eq!(row(json!({"kind": "manual"})).when, "Manual");
    assert_eq!(
        row(json!({"kind": "event", "event": "push"})).when,
        "On event push"
    );
}
