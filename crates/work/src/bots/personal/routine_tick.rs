use std::io;
use std::path::Path;

use super::def::Definition;
use super::episodes::{episode_id, Episode, EpisodeError, Episodes};
use super::home::BotHome;
use super::journal::{self, Step};
use super::reminders::{self, Reminder, Reminders};
use super::routines::{
    self, Clock, Fired, Routine, RoutineDecision, OUTCOME_ENDED, OUTCOME_RETRY, OUTCOME_STALE,
    OUTCOME_STARTED, OUTCOME_TIMED_OUT,
};

pub const STEP_DROPPED: &str = "routine_dropped_stale";
pub const STEP_STARTED: &str = "routine_started";
pub const STEP_ENDED: &str = "routine_ended";
pub const STEP_REMINDER: &str = "reminder_posted";
pub const STEP_TIMED_OUT: &str = "routine_timed_out";
pub const STEP_RETRY: &str = "routine_retry";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tick {
    pub fire: Vec<(Routine, i64)>,
    pub dropped: Vec<(String, i64)>,
    pub timed_out: Vec<(String, i64)>,
    pub reminders: Vec<Reminder>,
}

pub fn run_id(routine: &str, fire_at: i64) -> String {
    format!("routine-{routine}-{fire_at}")
}

fn log_row(path: &Path, routine: &str, fire_at: i64, now: i64, outcome: &str) -> io::Result<()> {
    routines::append_log(
        path,
        &Fired {
            routine: routine.to_string(),
            fire_at,
            at: now,
            outcome: outcome.to_string(),
            until: None,
        },
    )
}

pub fn tick(
    data: &Path,
    home: &BotHome,
    def: &Definition,
    paused: bool,
    installed_at: i64,
    now: i64,
) -> io::Result<Tick> {
    let mut out = Tick::default();
    if paused {
        return Ok(out);
    }
    let (org, bot) = (home.organization(), home.bot());
    let log_path = routines::log_path(data, org, bot);
    let on = routines::read_on(&routines::on_path(data, org, bot));
    let mut log = routines::read_log(&log_path);
    for r in &def.routines {
        if let Some(fire_at) = routines::overdue(&log, &r.id, now) {
            log_row(&log_path, &r.id, fire_at, now, OUTCOME_TIMED_OUT)?;
            let _ = journal::append(
                home,
                &Step {
                    at: now,
                    run: run_id(&r.id, fire_at),
                    trigger: r.id.clone(),
                    step: STEP_TIMED_OUT.into(),
                    label: String::new(),
                },
            );
            out.timed_out.push((r.id.clone(), fire_at));
            log = routines::read_log(&log_path);
        }
        let clock = Clock {
            on: on.contains(&r.id),
            since: installed_at,
            last_fired: routines::last_fired(&log, &r.id),
            running: routines::running(&log, &r.id),
        };
        let step = |name: &str, fire_at: i64| Step {
            at: now,
            run: run_id(&r.id, fire_at),
            trigger: r.id.clone(),
            step: name.to_string(),
            label: String::new(),
        };
        match routines::decide(r, clock, now) {
            RoutineDecision::Fire { fire_at, .. }
                if !routines::waiting(&log, &r.id, fire_at, now) =>
            {
                log_row(&log_path, &r.id, fire_at, now, OUTCOME_STARTED)?;
                let _ = journal::append(home, &step(STEP_STARTED, fire_at));
                out.fire.push((r.clone(), fire_at));
            }
            RoutineDecision::Stale { fire_at } => {
                log_row(&log_path, &r.id, fire_at, now, OUTCOME_STALE)?;
                let _ = journal::append(home, &step(STEP_DROPPED, fire_at));
                out.dropped.push((r.id.clone(), fire_at));
            }
            RoutineDecision::Fire { .. } | RoutineDecision::Busy { .. } | RoutineDecision::Idle => {
            }
        }
    }
    let mut store = Reminders::open(reminders::path(data, org, bot));
    out.reminders = store
        .take_due(now)
        .map_err(|e| io::Error::other(e.code()))?;
    for r in &out.reminders {
        let _ = journal::append(
            home,
            &Step {
                at: now,
                run: r.id.clone(),
                trigger: "reminder".into(),
                step: STEP_REMINDER.into(),
                label: r.text.clone(),
            },
        );
    }
    Ok(out)
}

pub fn retry(
    data: &Path,
    home: &BotHome,
    routine: &str,
    fire_at: i64,
    now: i64,
    until: Option<i64>,
) -> io::Result<bool> {
    let log_path = routines::log_path(data, home.organization(), home.bot());
    let first = routines::sent_back(&routines::read_log(&log_path), routine, fire_at).is_empty();
    routines::append_log(
        &log_path,
        &Fired {
            routine: routine.to_string(),
            fire_at,
            at: now,
            outcome: OUTCOME_RETRY.to_string(),
            until,
        },
    )?;
    let _ = journal::append(
        home,
        &Step {
            at: now,
            run: run_id(routine, fire_at),
            trigger: routine.to_string(),
            step: STEP_RETRY.into(),
            label: String::new(),
        },
    );
    Ok(first)
}

pub struct Finished<'a> {
    pub routine: &'a str,
    pub fire_at: i64,
    pub started: i64,
    pub summary: &'a str,
    pub marks: Vec<String>,
}

pub fn finish(
    data: &Path,
    home: &BotHome,
    done: Finished<'_>,
    now: i64,
) -> Result<Option<Episode>, EpisodeError> {
    let io_err = |e: io::Error| EpisodeError::Io(e.to_string());
    let log_path = routines::log_path(data, home.organization(), home.bot());
    log_row(&log_path, done.routine, done.fire_at, now, OUTCOME_ENDED).map_err(io_err)?;
    let id = run_id(done.routine, done.fire_at);
    journal::append(
        home,
        &Step {
            at: now,
            run: id.clone(),
            trigger: done.routine.to_string(),
            step: STEP_ENDED.into(),
            label: String::new(),
        },
    )
    .map_err(io_err)?;
    if done.summary.trim().is_empty() {
        return Ok(None);
    }
    let ep = Episode {
        id: episode_id(&id),
        source: format!("routine:{}:{}", done.routine, done.fire_at),
        when: done.started,
        ended: now,
        turns: 1,
        marks: done.marks,
        pinned: false,
        summary: done.summary.to_string(),
    };
    match Episodes::new(home).write(ep) {
        Ok(ep) => Ok(Some(ep)),
        Err(EpisodeError::Exists) => Ok(None),
        Err(e) => Err(e),
    }
}
