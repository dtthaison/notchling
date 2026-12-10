use std::path::{Path, PathBuf};
use std::sync::Arc;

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
}

struct Once {
    text: String,
    session: Option<String>,
    limit: Option<Option<i64>>,
}

fn run_once(
    spawner: &dyn Spawner,
    home: &BotHome,
    req_prompt: &str,
    hash: &str,
    pick: Option<&Choice>,
) -> Once {
    let mut once = Once {
        text: String::new(),
        session: None,
        limit: None,
    };
    let req = TurnRequest {
        bot: home.bot(),
        home: home.root(),
        prompt: req_prompt,
        resume: None,
        config_hash: hash,
        pick,
    };
    let Ok(mut run) = spawner.start(&req) else {
        return once;
    };
    while let Some(event) = run.next() {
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
    let base = prompt_of(routine);
    let checked = routine.skills.iter().any(|s| s == "morning-brief");
    let mut prompt = base.clone();
    let mut attempt = 0;
    loop {
        let once = run_once(spawner, home, &prompt, hash, pick);
        if once.limit.is_some() || !checked {
            return Ran {
                reply: once.text,
                issues: Vec::new(),
                limit: once.limit,
            };
        }
        let read = match (fetched, once.session.as_deref()) {
            (Some(f), Some(session)) => f(home.root(), session),
            _ => None,
        };
        let issues: Vec<_> = match &read {
            Some(links) => check_kit::check_brief(&once.text, links),
            None => check_kit::check_brief(&once.text, &[])
                .into_iter()
                .filter(|i| !matches!(i, check_kit::CheckIssue::UnreadLink(_)))
                .collect(),
        };
        match check_kit::verdict(&issues, attempt) {
            Verdict::Pass => {
                return Ran {
                    reply: once.text,
                    ..Ran::default()
                }
            }
            Verdict::EndWithIssues => {
                return Ran {
                    reply: once.text,
                    issues,
                    limit: None,
                }
            }
            Verdict::Again { .. } => {
                attempt += 1;
                prompt = format!("{base}\n\n{}", check_kit::feedback(&issues));
            }
        }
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

    fn tell(&self, n: BotNotice) {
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
        if !self.switch.is_on() {
            return pass;
        }
        let Ok(all) = personal::list(&self.store, &self.data) else {
            return pass;
        };
        for (home, st) in all.bots {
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
        let brain = self.routine_brain(&home, st, def, started);
        let me = self.clone();
        let job = move || {
            let ran = match &brain {
                Ok((hash, pick)) => {
                    let spawner = me.spawner();
                    let ran = run_routine(
                        spawner.as_ref(),
                        &home,
                        &routine,
                        hash,
                        pick.as_ref(),
                        me.fetched.get(),
                    );
                    if let (Some(reset), Some(choice), Some(sink)) =
                        (ran.limit, pick.as_ref(), me.holds.get())
                    {
                        sink(&choice.key(), reset);
                    }
                    ran
                }
                Err(_) => Ran::default(),
            };
            let now = (me.now)();
            let mut detail = if ran.reply.trim().is_empty() {
                t::bots::assistant_routine_empty().to_string()
            } else {
                ran.reply.clone()
            };
            if let Err(why) = &brain {
                detail = format!("{detail}\n{why}");
            }
            if !ran.issues.is_empty() {
                detail = format!(
                    "{detail}\n\n{}\n{}",
                    t::bots::assistant_routine_issues(),
                    check_kit::feedback(&ran.issues)
                );
            }
            me.tell(BotNotice {
                id: routine_tick::run_id(&routine.id, fire_at),
                title: t::bots::assistant_routine_title(home.bot(), &routine.id),
                detail,
                at: now,
            });
            let _ = routine_tick::finish(
                &me.data,
                &home,
                Finished {
                    routine: &routine.id,
                    fire_at,
                    started,
                    summary: &clip(&ran.reply),
                    marks: Vec::new(),
                },
                now,
            );
        };
        (self.spawn)(Box::new(job));
    }
}

#[cfg(test)]
#[path = "bots_personal_runner_tests.rs"]
mod tests;
