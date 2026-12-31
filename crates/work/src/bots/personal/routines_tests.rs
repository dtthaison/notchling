use super::def::parse;
use super::home_tests::temp_dir;
use super::routines::{
    append_log, decide, last_fired, log_path, parse_stale, read_log, running, wants_awake, window,
    Clock, Fired, Routine, RoutineDecision, DEFAULT_STALE_MS, HOUR_MS, MINUTE_MS, OUTCOME_ENDED,
    OUTCOME_STALE, OUTCOME_STARTED,
};
use super::session::SessionPlan;
use super::soul::ASSISTANT_DEF;
use crate::bots::trigger::civil_to_ms;

const DAY: i64 = 24 * HOUR_MS;

fn brief() -> Routine {
    Routine {
        id: "morning".into(),
        cron: "0 7 * * *".into(),
        tz: "UTC+7".into(),
        prompt: None,
        skills: vec!["morning-brief".into()],
        skip: vec![],
        stale_after_ms: DEFAULT_STALE_MS,
    }
}

fn start() -> i64 {
    civil_to_ms(2026, 12, 1, 0, 0, 0)
}

fn clock(last: Option<i64>, running: bool) -> Clock {
    Clock {
        on: true,
        since: start() - DAY,
        last_fired: last,
        running,
    }
}

fn log(path: &std::path::Path, routine: &str, fire_at: i64, at: i64, outcome: &str) {
    append_log(
        path,
        &Fired {
            routine: routine.into(),
            fire_at,
            at,
            outcome: outcome.into(),
            until: None,
        },
    )
    .expect("log");
}

#[test]
fn stale_after_takes_minutes_or_hours_up_to_a_day() {
    assert_eq!(parse_stale("90m"), Some(90 * MINUTE_MS));
    assert_eq!(parse_stale("3h"), Some(3 * HOUR_MS));
    assert_eq!(parse_stale("25h"), None);
    assert_eq!(parse_stale("0m"), None);
    assert_eq!(parse_stale("3d"), None);
    assert_eq!(parse_stale(""), None);
    assert_eq!(parse_stale("3é"), None);
    assert_eq!(parse_stale("é"), None);
}

#[test]
fn a_schedule_in_bot_toml_becomes_a_routine_and_a_bad_one_is_refused() {
    let def = format!(
        "{ASSISTANT_DEF}\n[[triggers]]\nid = \"morning\"\ncron = \"0 7 * * *\"\ntz = \"UTC+7\"\nstale_after = \"2h\"\n"
    );
    let d = parse(&def).expect("parse");
    assert_eq!(d.routines.len(), 1);
    assert_eq!(d.routines[0].stale_after_ms, 2 * HOUR_MS);
    let fast = def.replace("0 7 * * *", "*/5 * * * *");
    assert!(parse(&fast).is_err());
    let late = def.replace("\"2h\"", "\"3d\"");
    assert!(parse(&late).is_err());
}

#[test]
fn routines_always_start_a_fresh_session() {
    assert_eq!(brief().session_plan(), SessionPlan::Fresh);
}

#[test]
fn a_stale_routine_is_dropped_not_caught_up() {
    let r = brief();
    let seven_local = start();
    let three_pm = seven_local + 8 * HOUR_MS;
    assert_eq!(
        decide(&r, clock(Some(seven_local - DAY), false), three_pm),
        RoutineDecision::Stale {
            fire_at: seven_local
        }
    );
    assert_eq!(
        decide(
            &r,
            clock(Some(seven_local - DAY), false),
            seven_local + 10 * MINUTE_MS
        ),
        RoutineDecision::Fire {
            fire_at: seven_local,
            missed: 0
        }
    );
    assert_eq!(
        decide(&r, clock(Some(seven_local), false), three_pm),
        RoutineDecision::Idle
    );
}

#[test]
fn only_the_newest_missed_fire_runs() {
    let r = brief();
    let day3 = start() + 2 * DAY + 30 * MINUTE_MS;
    assert_eq!(
        decide(&r, clock(Some(start() - DAY), false), day3),
        RoutineDecision::Fire {
            fire_at: start() + 2 * DAY,
            missed: 2
        }
    );
}

#[test]
fn the_mac_wants_to_be_awake_only_inside_a_window() {
    let r = brief();
    let fire = start();
    let c = clock(Some(fire - DAY), false);
    let w = window(&r, c, fire - HOUR_MS).expect("window");
    assert_eq!(w, (fire - 2 * MINUTE_MS, fire + DEFAULT_STALE_MS));
    assert!(!wants_awake(&[(r.clone(), c)], fire - HOUR_MS));
    assert!(wants_awake(&[(r.clone(), c)], fire - MINUTE_MS));
    assert!(wants_awake(&[(r.clone(), c)], fire + HOUR_MS));
    let fired = clock(Some(fire), false);
    assert!(!wants_awake(&[(r.clone(), fired)], fire + HOUR_MS));
    assert!(wants_awake(
        &[(r.clone(), clock(Some(fire), true))],
        fire + HOUR_MS
    ));
    let off = Clock { on: false, ..c };
    assert!(!wants_awake(&[(r, off)], fire - MINUTE_MS));
}

#[test]
fn a_brief_runs_daily_for_two_weeks_with_no_stuck_run_and_no_repeated_notice() {
    let dir = temp_dir();
    let path = log_path(&dir, "Personal", "assistant");
    let r = brief();
    let tick = 5 * MINUTE_MS;
    let asleep = (start() + 3 * DAY - HOUR_MS, start() + 3 * DAY + 9 * HOUR_MS);
    let mut now = start() - HOUR_MS;
    let mut ends_at: Option<i64> = None;
    let mut notices = Vec::new();
    while now < start() + 14 * DAY - HOUR_MS {
        now += tick;
        if now > asleep.0 && now < asleep.1 {
            continue;
        }
        let rows = read_log(&path);
        if let Some(end) = ends_at {
            if now >= end {
                let fire_at = last_fired(&rows, &r.id).expect("fired");
                log(&path, &r.id, fire_at, now, OUTCOME_ENDED);
                ends_at = None;
                continue;
            }
        }
        let c = Clock {
            on: true,
            since: start() - DAY,
            last_fired: last_fired(&rows, &r.id),
            running: running(&rows, &r.id),
        };
        match decide(&r, c, now) {
            RoutineDecision::Fire { fire_at, .. } => {
                log(&path, &r.id, fire_at, now, OUTCOME_STARTED);
                ends_at = Some(now + 10 * MINUTE_MS);
            }
            RoutineDecision::Stale { fire_at } => {
                notices.push(fire_at);
                log(&path, &r.id, fire_at, now, OUTCOME_STALE);
            }
            RoutineDecision::Busy { .. } | RoutineDecision::Idle => {}
        }
    }
    let rows = read_log(&path);
    let started: Vec<i64> = rows
        .iter()
        .filter(|f| f.outcome == OUTCOME_STARTED)
        .map(|f| f.fire_at)
        .collect();
    let ended = rows.iter().filter(|f| f.outcome == OUTCOME_ENDED).count();
    assert_eq!(started.len(), 13);
    assert_eq!(ended, 13);
    assert_eq!(notices, vec![start() + 3 * DAY]);
    let mut unique = started.clone();
    unique.dedup();
    assert_eq!(unique, started);
    assert!(!running(&rows, &r.id));
}

#[test]
fn a_run_is_only_called_stale_after_every_attempt_could_have_used_its_deadline() {
    use super::routines::{RUN_ATTEMPTS, RUN_DEADLINE_MS, STALE_RUN_MS};
    assert_eq!(RUN_ATTEMPTS, super::check_kit::MAX_RETRIES as i64 + 1);
    const { assert!(STALE_RUN_MS > RUN_DEADLINE_MS * RUN_ATTEMPTS) };
}
