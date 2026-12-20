use super::*;
use crate::delegate::options::Tool;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn at(n: u64) -> SystemTime {
    UNIX_EPOCH + secs(n)
}

#[test]
fn the_reminder_comes_before_the_deadline_by_a_fifth_of_it_or_two_minutes() {
    assert_eq!(reminder_after(secs(1800)), Some(secs(1530)));
    assert_eq!(reminder_after(secs(600)), Some(secs(480)));
    assert_eq!(reminder_after(secs(200)), Some(secs(80)));
    assert_eq!(reminder_after(secs(100)), None);
    assert_eq!(reminder_after(secs(120)), None);
    for timeout in [121, 200, 600, 1400, 1800, 7200] {
        let after = reminder_after(secs(timeout)).unwrap();
        assert!(secs(timeout) - after >= secs(120));
    }
}

#[test]
fn the_clock_is_hours_minutes_seconds_in_utc() {
    assert_eq!(clock(at(3661)), "1970-01-01 01:01:01 UTC");
    assert_eq!(clock(at(0)), "1970-01-01 00:00:00 UTC");
    assert_eq!(clock(at(86_400 + 59)), "1970-01-02 00:00:59 UTC");
}

#[test]
fn the_notice_names_the_deadline_and_the_reminder() {
    let text = notice(secs(1800), at(36_000)).unwrap();
    assert!(text.starts_with("Notchling deadline: this job is stopped at 1970-01-01 10:30:00 UTC."));
    assert!(text.contains("From 1970-01-01 10:25:30 UTC, stop starting new work"));
    assert!(!text.contains("commit"));
    assert!(text.contains("goal, state, decisions, next step, files, checks"));
    assert_eq!(notice(secs(100), at(36_000)), None);
}

#[test]
fn the_brief_is_the_prompt_then_the_notice() {
    let text = brief("Fix the bug.", secs(1800), at(36_000));
    assert!(text.starts_with("Fix the bug.\n\nNotchling deadline:"));
    assert!(text.ends_with(&notice(secs(1800), at(36_000)).unwrap()));
    assert_eq!(brief("Fix the bug.", secs(100), at(36_000)), "Fix the bug.");
}

#[test]
fn a_job_that_writes_gets_the_working_rules_and_a_read_only_one_does_not() {
    let text = with_rules("Fix the bug.", true, true);
    assert!(text.starts_with("Fix the bug.\n\nHow to work on this job:"));
    assert!(text.contains("read the task map or index"));
    assert!(text.contains("search first, then about 150 lines at a time"));
    assert!(text.contains("each command under a time limit"));
    assert!(text.contains("run the project's checks before you end"));
    assert!(text.ends_with("the caller commits."));
    assert!(!text.contains("commit what passes"));
    assert!(!text.contains("the caller builds"));
    assert_eq!(with_rules("Review it.", false, true), "Review it.");
    let quiet = with_rules("Fix the bug.", true, false);
    assert!(quiet.contains("the caller builds, tests and commits"));
    assert!(!quiet.contains("build and test only what you touched"));
    assert!(!quiet.contains("commit what passes"));
    assert_eq!(with_rules("Review it.", false, false), "Review it.");
    let both = brief(&text, secs(1800), at(36_000));
    assert!(both.find("How to work").unwrap() < both.find("Notchling deadline").unwrap());
}

fn finished(seconds: f64) -> Outcome {
    let mut o = Outcome::new(Tool::Codex);
    o.seconds = seconds;
    o
}

#[test]
fn it_wrapped_up_only_when_it_ended_by_itself_after_the_reminder() {
    let timeout = secs(1800);
    assert!(wrapped_up(&finished(1530.0), timeout));
    assert!(wrapped_up(&finished(1700.0), timeout));
    assert!(!wrapped_up(&finished(1529.0), timeout));
    assert!(!wrapped_up(&finished(5.0), timeout));
    let mut timed_out = finished(1800.0);
    timed_out.timed_out = true;
    assert!(!wrapped_up(&timed_out, timeout));
    let mut failed = finished(1700.0);
    failed.error = Some("boom".into());
    assert!(!wrapped_up(&failed, timeout));
    assert!(!wrapped_up(&finished(95.0), secs(100)));
}

#[test]
fn a_multi_day_deadline_names_its_date() {
    assert_eq!(clock(at(1_785_000_000)), "2026-07-25 17:20:00 UTC");
    assert_eq!(clock(at(951_782_400 + 86_399)), "2000-02-29 23:59:59 UTC");
}

#[test]
fn every_rule_set_asks_for_assumptions_and_narrow_changes() {
    for rules in [RULES, RULES_NO_COMMANDS, RULES_SANDBOX] {
        assert!(rules.contains("change only what the task needs"));
        assert!(rules.contains("list each assumption in the handoff"));
    }
}

#[test]
fn the_project_checks_are_named_in_the_prompt_only_when_there_are_some() {
    assert_eq!(with_checks("go", &[]), "go");
    let commands = vec!["cargo fmt".to_string(), "cargo test".to_string()];
    let text = with_checks("go", &commands);
    assert!(text.starts_with("go\n\n"));
    assert!(
        text.ends_with(&notchling_locale::delegate::run_these_checks(
            "cargo fmt, cargo test"
        ))
    );
}
