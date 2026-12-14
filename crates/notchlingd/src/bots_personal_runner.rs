use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use notchling_engine::bots::personal::episodes::MARK_TAINTED;
use notchling_engine::bots::personal::turns::Turn;

use notchling_engine::bots::personal::brain::Choice;
use notchling_engine::bots::personal::check_kit::{self, Verdict};
use notchling_engine::bots::personal::def::Definition;
use notchling_engine::bots::personal::digest;
use notchling_engine::bots::personal::journal;
use notchling_engine::bots::personal::routine_tick::{self, Finished};
use notchling_engine::bots::personal::routines::{self, Clock, Routine};
use notchling_engine::bots::personal::turns::{BrainEvent, Spawner, TurnRequest};
use notchling_engine::bots::personal::{self as personal, BotHome};
use notchling_locale as t;

use super::PersonalOps;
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

fn prompt_of(r: &Routine) -> String {
    match &r.prompt {
        Some(p) if !p.trim().is_empty() => p.clone(),
        _ => r
            .skills
            .iter()
            .map(|s| format!("/{s}"))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

pub type Fetched = Arc<dyn Fn(&Path, &str) -> Option<Vec<String>> + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ran {
    pub reply: String,
    pub issues: Vec<check_kit::CheckIssue>,
    pub limit: Option<Option<i64>>,
    pub read: Vec<String>,
    pub unknown: bool,
    pub timed_out: bool,
}

impl Ran {
    pub fn marks(&self) -> Vec<String> {
        taint(self.unknown || !self.read.is_empty())
    }
}

struct Once {
    text: String,
    session: Option<String>,
    limit: Option<Option<i64>>,
    timed_out: bool,
}

fn run_once(
    spawner: &dyn Spawner,
    home: &BotHome,
    req_prompt: &str,
    (hash, pick): (&str, Option<&Choice>),
    within: Duration,
) -> Once {
    let mut once = Once {
        text: String::new(),
        session: None,
        limit: None,
        timed_out: false,
    };
    let req = TurnRequest {
        bot: home.bot(),
        home: home.root(),
        prompt: req_prompt,
        resume: None,
        config_hash: hash,
        pick,
        owner: false,
    };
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
        if let Ok(mut run) = spawner.start(&req) {
            while let Some(event) = run.next() {
                if fired.load(Ordering::SeqCst) {
                    break;
                }
                match event {
                    BrainEvent::Accepted { session } => once.session = session,
                    BrainEvent::Text(s) => once.text.push_str(&s),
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
        }
        let _ = done.send(());
    });
    once.timed_out = fired.load(Ordering::SeqCst);
    once
}

pub fn run_routine(
    spawner: &dyn Spawner,
    home: &BotHome,
    routine: &Routine,
    hash: &str,
    pick: Option<&Choice>,
    fetched: Option<&Fetched>,
) -> Ran {
    let within = Duration::from_millis(routines::RUN_DEADLINE_MS as u64);
    run_routine_within(spawner, home, routine, (hash, pick), fetched, within)
}

pub fn run_routine_within(
    spawner: &dyn Spawner,
    home: &BotHome,
    routine: &Routine,
    brain: (&str, Option<&Choice>),
    fetched: Option<&Fetched>,
    within: Duration,
) -> Ran {
    let base = prompt_of(routine);
    let checked = routine.skills.iter().any(|s| s == "morning-brief");
    let mut prompt = base.clone();
    let mut attempt = 0;
    loop {
        let once = run_once(spawner, home, &prompt, brain, within);
        let read = match (fetched, once.session.as_deref()) {
            (Some(f), Some(session)) => f(home.root(), session),
            _ => None,
        };
        let unknown = fetched.is_some() && read.is_none();
        let read = read.unwrap_or_default();
        let ran = Ran {
            reply: once.text,
            limit: once.limit,
            read,
            unknown,
            timed_out: once.timed_out,
            issues: Vec::new(),
        };
        if ran.timed_out || ran.limit.is_some() || !checked {
            return ran;
        }
        let issues: Vec<_> = check_kit::check_brief(&ran.reply, &ran.read)
            .into_iter()
            .filter(|i| {
                fetched.is_some() && !unknown || !matches!(i, check_kit::CheckIssue::UnreadLink(_))
            })
            .collect();
        match check_kit::verdict(&issues, attempt) {
            Verdict::Pass => return ran,
            Verdict::EndWithIssues => return Ran { issues, ..ran },
            Verdict::Again { .. } => {
                attempt += 1;
                prompt = format!("{base}\n\n{}", check_kit::feedback(&issues));
            }
        }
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
    let mut marks = notchling_engine::bots::personal::recall::Recall::new(home).read_marks(&ids);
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

    pub(super) fn settle(
        &self,
        home: &BotHome,
        routine: &Routine,
        (fire_at, started): (i64, i64),
        pick: Option<&Choice>,
        ran: Ran,
    ) {
        let now = (self.now)();
        let title = t::bots::assistant_routine_title(home.bot(), &routine.id);
        let id = routine_tick::run_id(&routine.id, fire_at);
        let read = self.end_routine_run(home, &id);
        if let Some(reset) = ran.limit {
            if let (Some(choice), Some(sink)) = (pick, self.holds.get()) {
                sink(&choice.key(), reset);
            }
            let _ = routine_tick::retry(&self.data, home, &routine.id, fire_at, now);
            self.tell(BotNotice {
                id,
                title,
                detail: t::bots::assistant_routine_limit().to_string(),
                at: now,
            });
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
    ) -> Result<(String, Option<Choice>), String> {
        let (model, effort) = super::pick_of(def);
        let pins = personal::check_run(home, st, &model, &effort)
            .map_err(|e| super::refused(&e).message)?;
        let pooled = self.pool_for(def, now).map_err(|e| e.message)?;
        let picked = self
            .brain_for(def, pooled.as_ref(), None, now)
            .map_err(|e| e.message)?;
        Ok((pins.config_hash, picked.map(|(choice, _)| choice)))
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
        let notice = |detail: String, at: i64| BotNotice {
            id: routine_tick::run_id(&routine.id, fire_at),
            title: t::bots::assistant_routine_title(home.bot(), &routine.id),
            detail,
            at,
        };
        let (hash, pick) = match self.routine_brain(&home, st, def, started) {
            Ok(brain) => brain,
            Err(why) => {
                let _ = routine_tick::retry(&self.data, &home, &routine.id, fire_at, started);
                self.tell(notice(
                    format!("{}\n{why}", t::bots::assistant_routine_retry()),
                    started,
                ));
                return;
            }
        };
        let me = self.clone();
        let job = move || {
            let placed = me.spawner_for(&home, super::reach_ops::ROUTINE_LIMIT);
            let spawner = placed.spawner();
            me.begin_routine_run(&home, &routine_tick::run_id(&routine.id, fire_at));
            let ran = run_routine(
                spawner.as_ref(),
                &home,
                &routine,
                &hash,
                pick.as_ref(),
                me.fetched.get(),
            );
            placed.done(
                &home,
                &routine_tick::run_id(&routine.id, fire_at),
                (me.now)(),
            );
            me.settle(&home, &routine, (fire_at, started), pick.as_ref(), ran);
        };
        (self.spawn)(Box::new(job));
    }
}

#[cfg(test)]
#[path = "bots_personal_runner_tests.rs"]
mod tests;
