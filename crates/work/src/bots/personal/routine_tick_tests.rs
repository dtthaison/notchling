use super::def::{parse, Definition};
use super::episodes::{Episodes, MARK_TAINTED};
use super::home_tests::{installed, load, temp_dir};
use super::journal;
use super::reminders::{self, Reminders};
use super::routine_tick::{
    finish, retry, tick, Finished, STEP_DROPPED, STEP_REMINDER, STEP_STARTED, STEP_TIMED_OUT,
};
use super::routines::{self, HOUR_MS, MINUTE_MS, STALE_RUN_MS};
use super::soul::ASSISTANT_DEF;
use crate::bots::trigger::civil_to_ms;

const DAY: i64 = 24 * HOUR_MS;

fn def() -> Definition {
    parse(&format!(
        "{ASSISTANT_DEF}\n[[triggers]]\nid = \"morning\"\ncron = \"0 7 * * *\"\ntz = \"UTC+7\"\nstale_after = \"3h\"\n"
    ))
    .expect("def")
}

fn start() -> i64 {
    civil_to_ms(2026, 12, 1, 0, 0, 0)
}

fn all_steps(home: &super::BotHome) -> Vec<journal::Step> {
    journal::days(home)
        .iter()
        .flat_map(|d| journal::read_day(home, d))
        .collect()
}

#[test]
fn a_routine_that_is_off_never_fires() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "Personal", "assistant").expect("load");
    let t = tick(
        &data,
        &home,
        &def(),
        false,
        start() - DAY,
        start() + MINUTE_MS,
    )
    .expect("tick");
    assert!(t.fire.is_empty() && t.dropped.is_empty());
}

#[test]
fn two_weeks_of_briefs_with_a_night_asleep_leave_one_drop_line_and_one_episode_a_run() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "Personal", "assistant").expect("load");
    let d = def();
    routines::set_on(
        &routines::on_path(&data, home.organization(), home.bot()),
        "morning",
        true,
    )
    .expect("on");
    let mut rem = Reminders::open(reminders::path(&data, home.organization(), home.bot()));
    rem.add("Water the plants", start() + 2 * HOUR_MS, start())
        .expect("add");
    let asleep = (start() + 3 * DAY - HOUR_MS, start() + 3 * DAY + 9 * HOUR_MS);
    let mut now = start() - HOUR_MS;
    let mut running: Option<(String, i64, i64)> = None;
    let mut posted = 0;
    let mut runs = 0;
    while now < start() + 14 * DAY - HOUR_MS {
        now += 5 * MINUTE_MS;
        if now > asleep.0 && now < asleep.1 {
            continue;
        }
        if let Some((id, fire_at, began)) = running.take() {
            let marks = if runs % 2 == 0 {
                vec![MARK_TAINTED.to_string()]
            } else {
                Vec::new()
            };
            finish(
                &data,
                &home,
                Finished {
                    routine: &id,
                    fire_at,
                    started: began,
                    summary: "Weather, calendar and three headlines.",
                    marks,
                },
                now,
            )
            .expect("finish");
            runs += 1;
            continue;
        }
        let t = tick(&data, &home, &d, false, start() - DAY, now).expect("tick");
        posted += t.reminders.len();
        assert!(t.fire.len() <= 1);
        if let Some((r, fire_at)) = t.fire.first() {
            running = Some((r.id.clone(), *fire_at, now));
        }
    }
    assert_eq!(runs, 13);
    assert_eq!(posted, 1);
    let steps = all_steps(&home);
    let dropped: Vec<_> = steps.iter().filter(|s| s.step == STEP_DROPPED).collect();
    assert_eq!(dropped.len(), 1);
    assert_eq!(steps.iter().filter(|s| s.step == STEP_STARTED).count(), 13);
    assert_eq!(steps.iter().filter(|s| s.step == STEP_REMINDER).count(), 1);
    let eps = Episodes::new(&home).list();
    assert_eq!(eps.len(), 13);
    let asleep_day = journal::day_of(asleep.1);
    let digest = super::digest::of_day(&home, &asleep_day);
    assert_eq!(digest.routines_dropped, vec!["morning".to_string()]);
    assert_eq!(digest.routines_started, 0);
    assert!(digest.worth_a_notice());
    let first = super::digest::of_day(&home, &journal::day_of(start()));
    assert_eq!(
        (
            first.routines_started,
            first.routines_ended,
            first.reminders_posted,
            first.episodes_written
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(
        eps.iter()
            .filter(|e| e.marks == vec![MARK_TAINTED.to_string()])
            .count(),
        7
    );
}

#[test]
fn a_paused_bot_skips_its_routines_and_holds_reminders() {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "Personal", "assistant").expect("load");
    routines::set_on(
        &routines::on_path(&data, home.organization(), home.bot()),
        "morning",
        true,
    )
    .expect("on");
    let mut rem = Reminders::open(reminders::path(&data, home.organization(), home.bot()));
    rem.add("Stretch", start() + MINUTE_MS, start())
        .expect("add");
    let t = tick(
        &data,
        &home,
        &def(),
        true,
        start() - DAY,
        start() + 5 * MINUTE_MS,
    )
    .expect("tick");
    assert!(t.fire.is_empty() && t.reminders.is_empty());
    let t = tick(
        &data,
        &home,
        &def(),
        false,
        start() - DAY,
        start() + 5 * MINUTE_MS,
    )
    .expect("tick");
    assert_eq!(t.fire.len(), 1);
    assert_eq!(t.reminders.len(), 1);
}

fn armed() -> (std::path::PathBuf, super::BotHome) {
    let data = temp_dir();
    installed(&data);
    let (home, _) = load(&data, "Personal", "assistant").expect("load");
    assert_eq!(
        home.organization(),
        notchling_engine::organizations::PERSONAL_ID
    );
    routines::set_on(
        &routines::on_path(&data, home.organization(), home.bot()),
        "morning",
        true,
    )
    .expect("on");
    (data, home)
}

#[test]
fn a_run_that_never_ends_is_closed_at_the_next_tick_after_its_deadline() {
    let (data, home) = armed();
    let d = def();
    let first = tick(&data, &home, &d, false, start() - DAY, start() + MINUTE_MS).expect("tick");
    assert_eq!(first.fire.len(), 1);
    let log = routines::log_path(&data, home.organization(), home.bot());
    let early = tick(
        &data,
        &home,
        &d,
        false,
        start() - DAY,
        start() + 10 * MINUTE_MS,
    )
    .expect("tick");
    assert!(early.timed_out.is_empty());
    assert!(routines::running(&routines::read_log(&log), "morning"));
    let late = start() + 2 * MINUTE_MS + STALE_RUN_MS;
    let closed = tick(&data, &home, &d, false, start() - DAY, late).expect("tick");
    assert_eq!(closed.timed_out, vec![("morning".to_string(), start())]);
    assert!(!routines::running(&routines::read_log(&log), "morning"));
    assert!(all_steps(&home).iter().any(|s| s.step == STEP_TIMED_OUT));
    let next = tick(
        &data,
        &home,
        &d,
        false,
        start() - DAY,
        start() + DAY + MINUTE_MS,
    )
    .expect("tick");
    assert_eq!(next.fire.len(), 1);
}

#[test]
fn a_run_sent_back_for_retry_fires_again_at_the_next_tick() {
    let (data, home) = armed();
    let d = def();
    let first = tick(&data, &home, &d, false, start() - DAY, start() + MINUTE_MS).expect("tick");
    assert_eq!(first.fire.len(), 1);
    retry(
        &data,
        &home,
        "morning",
        start(),
        start() + 2 * MINUTE_MS,
        None,
    )
    .expect("retry");
    let again = tick(
        &data,
        &home,
        &d,
        false,
        start() - DAY,
        start() + 3 * MINUTE_MS,
    )
    .expect("tick");
    assert_eq!(again.fire.len(), 1);
    assert_eq!(again.fire[0].1, start());
}

#[test]
fn a_run_sent_back_waits_longer_each_time_and_until_a_later_reset() {
    let (data, home) = armed();
    let d = def();
    let at = |minute: i64| start() + minute * MINUTE_MS;
    let fires = |minute: i64| {
        let t = tick(&data, &home, &d, false, start() - DAY, at(minute)).expect("tick");
        !t.fire.is_empty()
    };
    let back = |minute: i64, until: Option<i64>| {
        retry(&data, &home, "morning", start(), at(minute), until).expect("retry")
    };
    assert!(fires(0));
    assert!(back(0, None));
    let mut last = 0;
    for wait in [1, 2, 4, 8, 15, 15] {
        assert!(!fires(last + wait - 1), "{wait} after {last}");
        last += wait;
        assert!(fires(last), "{wait} before {last}");
        assert!(!back(last, None));
    }
    assert!(!back(last, Some(at(last + 40))));
    assert!(!fires(last + 39));
    assert!(fires(last + 40));
}
