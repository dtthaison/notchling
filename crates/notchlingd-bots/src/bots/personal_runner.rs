use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use notchling_work::bots::personal::episodes::MARK_TAINTED;
use notchling_work::bots::personal::turns::Turn;

use notchling_locale as t;
use notchling_work::bots::personal::brain::{self, Choice};
use notchling_work::bots::personal::check_kit::{self, Ending};
use notchling_work::bots::personal::core_notes::{with_notes, CoreNotes};
use notchling_work::bots::personal::def::Definition;
use notchling_work::bots::personal::digest;
use notchling_work::bots::personal::journal;
use notchling_work::bots::personal::routine_tick::{self, Finished};
use notchling_work::bots::personal::routines::{self, prompt_of, Clock, Routine};
use notchling_work::bots::personal::taint::RunMarks;
use notchling_work::bots::personal::turns::{BrainEvent, RunGuard, Spawner, TurnRequest};
use notchling_work::bots::personal::{self as personal, BotHome};

use super::turns::guard::has_no_gate;
use super::PersonalOps;
use crate::bots_first_asks::on_job;
use crate::bots_loop::Sweep;

pub const ROUTINE_SWEEP_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;
const SUMMARY_CHARS: usize = 1_200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BotNotice {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub at: i64,
}

pub type Notify = Arc<dyn Fn(BotNotice) + Send + Sync>;

pub type Close = Arc<dyn Fn(&str) + Send + Sync>;

type Brains = Result<(String, Vec<Choice>, CoreNotes), String>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RoutinePass {
    pub fired: usize,
    pub dropped: usize,
    pub reminders: usize,
    pub digests: usize,
    pub awake: bool,
}

pub struct RoutineSweep(pub Arc<PersonalOps>);

impl Sweep for RoutineSweep {
    fn sweep(&self, now_ms: i64) {
        let _ = self.0.routine_pass(now_ms);
    }

    fn every_ms(&self) -> i64 {
        ROUTINE_SWEEP_MS
    }
}

pub type Fetched = Arc<dyn Fn(&Path, &str) -> Option<Vec<String>> + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    pub pick: Option<Choice>,
    pub reply: String,
    pub issues: Vec<check_kit::CheckIssue>,
    pub limit: Option<Option<i64>>,
    pub read: Vec<String>,
    pub unknown: bool,
    pub links_known: bool,
    pub timed_out: bool,
    pub refused: Vec<String>,
    pub told: RunMarks,
}

impl Ran {
    pub fn marks(&self) -> Vec<String> {
        let read = RunMarks::from_marks(&taint(self.unknown || !self.read.is_empty()));
        self.told.and(read).marks()
    }
}

#[derive(Default)]
struct Once {
    pick: Option<Choice>,
    text: String,
    session: Option<String>,
    limit: Option<Option<i64>>,
    timed_out: bool,
    refused: Vec<String>,
    told: RunMarks,
}

impl Once {
    fn settle(&mut self, refused: &[(Choice, BrainEvent)]) {
        let Some((choice, end)) = brain::settled(refused) else {
            return;
        };
        self.pick = Some(choice.clone());
        match end {
            BrainEvent::Limit { reset_at } => self.limit = Some(*reset_at),
            _ => self.refused = refused.iter().map(super::turns::refusal_line).collect(),
        }
    }
}

fn run_once(
    spawner: &dyn Spawner,
    home: &BotHome,
    (req_prompt, notes): (&str, &CoreNotes),
    (hash, picks): (&str, &[Choice]),
    within: Duration,
) -> Once {
    let mut once = Once::default();
    let fired = AtomicBool::new(false);
    let (done, wait) = mpsc::channel::<()>();
    std::thread::scope(|s| {
        let fired = &fired;
        s.spawn(move || {
            if let Err(mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(within) {
                fired.store(true, Ordering::SeqCst);
                spawner.stop(home.root());
            }
        });
        let mut picks = picks.iter();
        let mut pick = picks.next();
        let mut refused: Vec<(Choice, BrainEvent)> = Vec::new();
        loop {
            let (known, marks) = notes.given(!has_no_gate(pick));
            let req = TurnRequest {
                bot: home.bot(),
                home: home.root(),
                prompt: &with_notes(&known, req_prompt),
                resume: None,
                config_hash: hash,
                pick,
                owner: false,
                guard: RunGuard { turn: None, marks },
            };
            let Ok(mut run) = spawner.start(&req) else {
                if fired.load(Ordering::SeqCst) {
                    refused.clear();
                }
                break;
            };
            once.pick = pick.cloned();
            once.told = marks;
            if let (Some(choice), Some(end)) = (pick, run.refused()) {
                refused.push((choice.clone(), end));
                pick = picks.next();
                if pick.is_some() && !fired.load(Ordering::SeqCst) {
                    continue;
                }
                break;
            }
            refused.clear();
            while let Some(event) = run.next() {
                if fired.load(Ordering::SeqCst) {
                    break;
                }
                match event {
                    BrainEvent::Accepted { session } => once.session = session,
                    BrainEvent::Text(s) => once.text.push_str(&s),
                    BrainEvent::Marks(marks) => once.told = once.told.and(marks),
                    BrainEvent::Limit { reset_at } => {
                        once.limit = Some(reset_at);
                        break;
                    }
                    BrainEvent::Done
                    | BrainEvent::Lost
                    | BrainEvent::Failed { .. }
                    | BrainEvent::Refused { .. } => break,
                    _ => {}
                }
            }
            break;
        }
        once.settle(&refused);
        let _ = done.send(());
    });
    once.timed_out = fired.load(Ordering::SeqCst);
    once
}

pub fn run_routine(
    spawner: &dyn Spawner,
    home: &BotHome,
    (routine, notes): (&Routine, &CoreNotes),
    hash: &str,
    picks: &[Choice],
    fetched: Option<&Fetched>,
) -> Ran {
    let within = Duration::from_millis(routines::RUN_DEADLINE_MS as u64);
    let routine = (routine, notes);
    run_routine_within(spawner, home, routine, (hash, picks), fetched, within)
}

impl check_kit::Attempt for Ran {
    fn reply(&self) -> &str {
        &self.reply
    }

    fn read(&self) -> &[String] {
        &self.read
    }

    fn links_known(&self) -> bool {
        self.links_known
    }

    fn stopped(&self) -> bool {
        self.timed_out || self.limit.is_some() || !self.refused.is_empty()
    }
}

pub fn run_routine_within(
    spawner: &dyn Spawner,
    home: &BotHome,
    (routine, notes): (&Routine, &CoreNotes),
    brain: (&str, &[Choice]),
    fetched: Option<&Fetched>,
    within: Duration,
) -> Ran {
    let mut told = RunMarks::default();
    let done = check_kit::run_checked(
        &prompt_of(routine),
        routines::checked(routine),
        &mut |prompt| {
            let once = run_once(spawner, home, (prompt, notes), brain, within);
            told = told.and(once.told);
            let read = match (fetched, once.session.as_deref()) {
                (Some(f), Some(session)) => f(home.root(), session),
                _ => None,
            };
            let unknown = fetched.is_some() && read.is_none();
            Ran {
                pick: once.pick,
                reply: once.text,
                limit: once.limit,
                read: read.unwrap_or_default(),
                unknown,
                links_known: fetched.is_some() && !unknown,
                timed_out: once.timed_out,
                refused: once.refused,
                told,
                issues: Vec::new(),
            }
        },
    );
    match done.ending {
        Ending::Issues => Ran {
            issues: done.issues,
            ..done.last
        },
        Ending::Stopped | Ending::Unchecked | Ending::Pass => done.last,
    }
}

pub fn taint(read_web: bool) -> Vec<String> {
    if read_web {
        vec![MARK_TAINTED.to_string()]
    } else {
        Vec::new()
    }
}

pub fn marks_of(fetched: Option<&Fetched>, home: &BotHome, turns: &[Turn]) -> Vec<String> {
    let ids: Vec<&str> = turns.iter().map(|t| t.id.as_str()).collect();
    let mut marks = notchling_work::bots::personal::recall::Recall::new(home).read_marks(&ids);
    let Some(f) = fetched else {
        return marks;
    };
    let may_have_read = turns.iter().any(|t| {
        t.session
            .as_deref()
            .and_then(|s| f(home.root(), s))
            .is_none_or(|links| !links.is_empty())
    });
    marks.extend(taint(may_have_read));
    marks.sort();
    marks.dedup();
    marks
}

pub fn issue_line(issue: &check_kit::CheckIssue) -> String {
    use check_kit::CheckIssue as I;
    match issue {
        I::Empty => t::bots::assistant_check_empty().to_string(),
        I::TooLong { words } => t::bots::assistant_check_too_long(
            &words.to_string(),
            &check_kit::BRIEF_MAX_WORDS.to_string(),
        ),
        I::TooManyItems { items } => t::bots::assistant_check_too_many(
            &items.to_string(),
            &check_kit::BRIEF_MAX_ITEMS.to_string(),
        ),
        I::Placeholder(p) => t::bots::assistant_check_placeholder(p),
        I::UnreadLink(u) => t::bots::assistant_check_unread(u),
        I::BadLink(u) => t::bots::assistant_check_bad_link(u),
    }
}

fn digest_mark(data: &Path, home: &BotHome) -> PathBuf {
    routines::on_path(data, home.organization(), home.bot())
        .with_file_name(format!("{}.digest", home.bot()))
}

pub fn digest_notice(home: &BotHome, day: &str, at: i64) -> Option<BotNotice> {
    let d = digest::of_day(home, day);
    if !d.worth_a_notice() {
        return None;
    }
    let mut lines = Vec::new();
    if d.routines_ended > 0 {
        lines.push(t::bots::assistant_digest_routines(d.routines_ended as i64));
    }
    if !d.routines_dropped.is_empty() {
        lines.push(t::bots::assistant_digest_dropped(
            d.routines_dropped.len() as i64
        ));
    }
    if d.reminders_posted > 0 {
        lines.push(t::bots::assistant_digest_reminders(
            d.reminders_posted as i64,
        ));
    }
    if d.episodes_written > 0 {
        lines.push(t::bots::assistant_digest_remembered(
            d.episodes_written as i64,
        ));
    }
    Some(BotNotice {
        id: format!("bot-digest:{}/{}:{day}", home.organization(), home.bot()),
        title: t::bots::assistant_digest_title(home.bot()),
        detail: lines.join("\n"),
        at,
    })
}

fn clip(s: &str) -> String {
    s.chars().take(SUMMARY_CHARS).collect()
}

impl PersonalOps {
    pub fn bind_notify(&self, notify: Notify) {
        let _ = self.notify.set(notify);
    }

    pub fn bind_close(&self, close: Close) {
        let _ = self.closer.set(close);
    }

    pub(crate) fn tell(&self, n: BotNotice) {
        if let Some(f) = self.notify.get() {
            f(n);
        }
    }

    fn post_digest(&self, home: &BotHome, now: i64) -> bool {
        let yesterday = journal::day_of(now - DAY_MS);
        let mark = digest_mark(&self.data, home);
        let done = std::fs::read_to_string(&mark).unwrap_or_default();
        if done.trim() >= yesterday.as_str() {
            return false;
        }
        if let Some(parent) = mark.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&mark, &yesterday);
        match digest_notice(home, &yesterday, now) {
            Some(n) => {
                self.tell(n);
                true
            }
            None => false,
        }
    }

    pub fn routine_pass(self: &Arc<Self>, now: i64) -> RoutinePass {
        let mut pass = RoutinePass::default();
        if !self.switch.is_on() || self.notify.get().is_none() {
            return pass;
        }
        let Ok(all) = personal::list(&self.store, &self.data) else {
            return pass;
        };
        for (home, st) in all.bots {
            self.recall_tick(&home);
            let Ok(def) = personal::definition(&home) else {
                continue;
            };
            let Ok(tick) =
                routine_tick::tick(&self.data, &home, &def, st.paused, st.installed_at, now)
            else {
                continue;
            };
            for r in &tick.reminders {
                pass.reminders += 1;
                self.tell(BotNotice {
                    id: format!(
                        "bot-reminder:{}/{}:{}",
                        home.organization(),
                        home.bot(),
                        r.id
                    ),
                    title: t::bots::assistant_reminder_title(home.bot()),
                    detail: r.text.clone(),
                    at: now,
                });
            }
            pass.dropped += tick.dropped.len();
            for (routine, fire_at) in tick.fire {
                pass.fired += 1;
                self.start_routine(home.clone(), &st, &def, routine, fire_at, now);
            }
            if self.post_digest(&home, now) {
                pass.digests += 1;
            }
            pass.awake |= self.wants_awake(&home, &def, &st, now);
        }
        pass
    }

    fn wants_awake(
        &self,
        home: &BotHome,
        def: &Definition,
        st: &personal::BotState,
        now: i64,
    ) -> bool {
        let on = routines::read_on(&routines::on_path(
            &self.data,
            home.organization(),
            home.bot(),
        ));
        let log = routines::read_log(&routines::log_path(
            &self.data,
            home.organization(),
            home.bot(),
        ));
        let pairs: Vec<(Routine, Clock)> = def
            .routines
            .iter()
            .map(|r| {
                (
                    r.clone(),
                    Clock {
                        on: !st.paused && on.contains(&r.id),
                        since: st.installed_at,
                        last_fired: routines::last_fired(&log, &r.id),
                        running: routines::running(&log, &r.id),
                    },
                )
            })
            .collect();
        routines::wants_awake(&pairs, now)
    }

    pub fn badges(&self) -> Vec<(PathBuf, serde_json::Value)> {
        let Ok(all) = personal::list(&self.store, &self.data) else {
            return Vec::new();
        };
        all.bots
            .iter()
            .map(|(home, st)| {
                let soul = personal::current_soul(home).ok();
                (
                    home.root().to_path_buf(),
                    serde_json::json!({
                        "name": home.bot(),
                        "title": soul.as_ref().map(|s| s.name.clone()),
                        "avatar": soul.as_ref().and_then(|s| s.avatar.clone()),
                        "colour": soul.as_ref().map(|s| s.colour.clone()),
                        "paused": st.paused,
                    }),
                )
            })
            .collect()
    }

    pub fn awake_wanted(&self, now: i64) -> bool {
        if !self.switch.is_on() {
            return false;
        }
        let Ok(all) = personal::list(&self.store, &self.data) else {
            return false;
        };
        all.bots.iter().any(|(home, st)| {
            personal::definition(home).is_ok_and(|def| self.wants_awake(home, &def, st, now))
        })
    }

    fn send_back(
        &self,
        home: &BotHome,
        routine: &str,
        (fire_at, now): (i64, i64),
        until: Option<i64>,
        detail: String,
    ) {
        let first = routine_tick::retry(&self.data, home, routine, fire_at, now, until);
        if first.unwrap_or(true) {
            self.tell(BotNotice {
                id: routine_tick::run_id(routine, fire_at),
                title: t::bots::assistant_routine_title(home.bot(), routine),
                detail,
                at: now,
            });
        }
    }

    fn close_earlier(&self, home: &BotHome, routine: &str, fire_at: i64) {
        let Some(close) = self.closer.get() else {
            return;
        };
        let path = routines::log_path(&self.data, home.organization(), home.bot());
        for at in routines::unrun(&routines::read_log(&path), routine) {
            if at != fire_at {
                close(&routine_tick::run_id(routine, at));
            }
        }
    }

    pub(super) fn settle(
        &self,
        home: &BotHome,
        routine: &Routine,
        (fire_at, started, reset): (i64, i64, Option<i64>),
        pick: Option<&Choice>,
        ran: Ran,
    ) {
        let now = (self.now)();
        let title = t::bots::assistant_routine_title(home.bot(), &routine.id);
        let id = routine_tick::run_id(&routine.id, fire_at);
        let read = self.end_routine_run(home, &id);
        if let Some(limit) = ran.limit {
            if let (Some(choice), Some(sink)) = (pick, self.holds.get()) {
                sink(&choice.key(), limit);
            }
            let until = [limit, reset].into_iter().flatten().min();
            let detail = t::bots::assistant_routine_limit().to_string();
            self.send_back(home, &routine.id, (fire_at, now), until, detail);
            return;
        }
        if !ran.refused.is_empty() && !ran.timed_out {
            let why = ran.refused.join("\n");
            let detail = format!("{}\n{why}", t::bots::assistant_routine_retry());
            self.send_back(home, &routine.id, (fire_at, now), reset, detail);
            return;
        }
        let mut detail = if ran.timed_out {
            t::bots::assistant_routine_timed_out().to_string()
        } else if ran.reply.trim().is_empty() {
            t::bots::assistant_routine_empty().to_string()
        } else {
            ran.reply.clone()
        };
        if ran.unknown && !ran.timed_out {
            detail = format!("{detail}\n\n{}", t::bots::assistant_routine_unchecked());
        }
        if !ran.issues.is_empty() {
            let lines: Vec<String> = ran.issues.iter().map(issue_line).collect();
            detail = format!(
                "{detail}\n\n{}\n{}",
                t::bots::assistant_routine_issues(),
                lines.join("\n")
            );
        }
        self.close_earlier(home, &routine.id, fire_at);
        self.tell(BotNotice {
            id,
            title,
            detail,
            at: now,
        });
        let _ = routine_tick::finish(
            &self.data,
            home,
            Finished {
                routine: &routine.id,
                fire_at,
                started,
                summary: &if ran.timed_out {
                    String::new()
                } else {
                    clip(&ran.reply)
                },
                marks: {
                    let mut marks = ran.marks();
                    marks.extend(read);
                    marks.sort();
                    marks.dedup();
                    marks
                },
            },
            now,
        );
    }

    pub fn bind_fetched(&self, fetched: Fetched) {
        let _ = self.fetched.set(fetched);
    }

    fn routine_brain(
        &self,
        home: &BotHome,
        st: &personal::BotState,
        def: &Definition,
        now: i64,
    ) -> (Brains, Option<i64>) {
        let mut reset = None;
        let mut brain = || {
            let (model, effort) = super::pick_of(def);
            let pins = personal::check_run(home, st, &model, &effort)
                .map_err(|e| super::refused(&e).message)?;
            let pooled = self.pool_for(def, now).map_err(|e| e.message)?;
            reset = pooled.as_ref().and_then(|(all, holds)| {
                brain::soonest(&brain::narrow(all, &def.brain), holds, now)
            });
            let picked = self
                .brain_for(def, pooled.as_ref(), None, (false, now))
                .map_err(|e| e.message)?;
            let first = picked.first.map(|(choice, _)| choice);
            let picks = first.into_iter().chain(picked.spare).collect();
            let mem = self.memory_of(home).map_err(|e| e.message)?;
            Ok((pins.config_hash, picks, mem.core_notes()))
        };
        let found = brain();
        (found, reset)
    }

    fn start_routine(
        self: &Arc<Self>,
        home: BotHome,
        st: &personal::BotState,
        def: &Definition,
        routine: Routine,
        fire_at: i64,
        started: i64,
    ) {
        let run = routine_tick::run_id(&routine.id, fire_at);
        let asked = format!("routine {} {run}", home.root().display());
        let (found, reset) = {
            let _job = on_job(&asked);
            self.routine_brain(&home, st, def, started)
        };
        let (hash, picks, notes) = match found {
            Ok(brain) => brain,
            Err(why) => {
                let detail = format!("{}\n{why}", t::bots::assistant_routine_retry());
                self.send_back(&home, &routine.id, (fire_at, started), reset, detail);
                return;
            }
        };
        let me = self.clone();
        let job = move || {
            let _job = on_job(asked);
            let placed = me.spawner_for(&home, super::reach_ops::ROUTINE_LIMIT);
            let spawner = placed.spawner();
            me.begin_routine_run(&home, &routine_tick::run_id(&routine.id, fire_at));
            let ran = run_routine(
                spawner.as_ref(),
                &home,
                (&routine, &notes),
                &hash,
                &picks,
                me.fetched.get(),
            );
            placed.done(
                &home,
                &routine_tick::run_id(&routine.id, fire_at),
                (me.now)(),
            );
            let pick = ran.pick.clone();
            let times = (fire_at, started, reset);
            me.settle(&home, &routine, times, pick.as_ref(), ran);
        };
        (self.spawn)(Box::new(job));
    }
}

#[cfg(test)]
#[path = "personal_runner_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "personal_runner_retry_tests.rs"]
mod retry_tests;

#[cfg(test)]
#[path = "personal_notes_tests.rs"]
mod notes_tests;
