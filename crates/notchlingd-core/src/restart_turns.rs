use crate::layout::Layout;
use crate::left_turns::{ApartSources, End, Left, LeftTurns};
use crate::outbox_ops::Ahead;
use crate::process_facts::since_boot;
use notchling_engine::delegate::claude_jobs::Proc;
use notchling_engine::settings::Settings;
use notchling_engine::tools::notchling_agent::list::ROW_PREFIX;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub const KEY: &str = "continueAfterRestart";
pub const FILE: &str = notchling_engine::tools::held_turns::FILE;
pub const PROMPT: &str = "Notchling restarted while you worked, and that cut off your turn. Check what is already done, then continue where you left off.";
pub const WINDOW_MS: i64 = 30 * 60 * 1000;
const BEAT_MS: i64 = 60 * 1000;
const SETTLE_MS: i64 = 5 * 1000;
const MOST: u32 = 2;
const FORCE_MS: i64 = 5 * 1000;
const NOTED_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    turns: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    apart: BTreeMap<String, Apart>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    continued: BTreeMap<String, Continued>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    held: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Apart {
    at: i64,
    since: i64,
    process: Proc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stopped: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Continued {
    times: u32,
    at: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    gave_up: bool,
    #[serde(skip)]
    worked: bool,
}

impl Continued {
    fn same_as(&self, before: &Continued) -> bool {
        (self.times, self.at, self.gave_up) == (before.times, before.at, before.gave_up)
    }
}

impl Kept {
    fn same_as(&self, before: &Kept) -> bool {
        self.turns.len() == before.turns.len()
            && self.apart.len() == before.apart.len()
            && self.continued.len() == before.continued.len()
            && self.held == before.held
            && self.turns.iter().all(|(session, at)| {
                let old = before.turns.get(session);
                old.is_some_and(|old| at - old < BEAT_MS)
            })
            && self.apart.iter().all(|(session, turn)| {
                let old = before.apart.get(session);
                old.is_some_and(|old| {
                    old.process == turn.process
                        && old.stopped == turn.stopped
                        && turn.at - old.at < BEAT_MS
                })
            })
            && self.continued.iter().all(|(session, turn)| {
                let old = before.continued.get(session);
                old.is_some_and(|old| turn.same_as(old))
            })
    }

    fn is_empty(&self) -> bool {
        self.turns.is_empty() && self.apart.is_empty() && self.continued.is_empty()
    }
}

type Turns = Box<dyn Fn() -> Vec<String> + Send + Sync>;
type Sender = Box<dyn Fn(&str, &str) -> Result<bool, String> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tell {
    Now,
    PastTheQueue,
    NotNeeded,
    Later,
}

pub fn tell(ahead: Ahead, session: &str, open: bool) -> Tell {
    match ahead {
        Ahead::Nothing => Tell::Now,
        Ahead::InQueue if session.starts_with(ROW_PREFIX) && !open => Tell::PastTheQueue,
        Ahead::InQueue | Ahead::Message => Tell::NotNeeded,
        Ahead::Stuck => Tell::Later,
    }
}

pub struct TurnSources {
    pub enabled: Box<dyn Fn() -> bool + Send + Sync>,
    pub ended_with_us: Turns,
    pub working: Turns,
    pub busy: Box<dyn Fn(&str) -> bool + Send + Sync>,
    pub can_act: Box<dyn Fn() -> bool + Send + Sync>,
    pub send: Sender,
}

struct State {
    left: BTreeMap<String, i64>,
    apart: BTreeMap<String, Apart>,
    continued: BTreeMap<String, Continued>,
    written: Kept,
    began_ms: Option<i64>,
    stopped: bool,
}

pub struct RestartTurns {
    file: PathBuf,
    sources: TurnSources,
    apart: Option<ApartSources>,
    said: Mutex<BTreeSet<String>>,
    state: Mutex<State>,
}

pub fn setting(layout: &Layout) -> Box<dyn Fn() -> bool + Send + Sync> {
    let file = layout.data_dir.join("settings.json");
    Box::new(move || Settings::open(&file).is_ok_and(|s| s.get_bool(KEY).unwrap_or(true)))
}

impl RestartTurns {
    pub fn open(data_dir: &Path, sources: TurnSources) -> RestartTurns {
        let file = data_dir.join(FILE);
        let written = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice::<Kept>(&text).ok())
            .unwrap_or_default();
        RestartTurns {
            file,
            sources,
            apart: None,
            said: Mutex::default(),
            state: Mutex::new(State {
                left: written.turns.clone(),
                apart: BTreeMap::new(),
                continued: written.continued.clone(),
                written,
                began_ms: None,
                stopped: false,
            }),
        }
    }

    pub fn with_apart(mut self, apart: ApartSources) -> RestartTurns {
        let apart_booted = apart.booted_ms;
        self.apart = Some(apart);
        {
            let mut state = self.state();
            state.apart = state.written.apart.clone();
            for turn in state.apart.values_mut() {
                if !since_boot(turn.at, apart_booted) {
                    turn.process.start = None;
                }
            }
            self.show(&state);
        }
        self
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn said(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn left_running(&self) -> Arc<LeftTurns> {
        let held = self.apart.as_ref().map(|apart| apart.held.clone());
        held.unwrap_or_default()
    }

    pub fn working(&self) -> Vec<String> {
        (self.sources.working)()
    }

    pub fn user_said(&self, session: &str) {
        self.said().insert(session.to_string());
    }

    pub fn let_go(&self, session: &str, now_ms: i64) -> bool {
        let mut state = self.state();
        if state.stopped {
            return false;
        }
        state.left.remove(session);
        state.continued.remove(session);
        let process = state.apart.get(session).map(|turn| turn.process);
        let ends = process
            .zip(self.apart.as_ref())
            .is_some_and(|(process, sources)| sources.end(&process, End::Ask));
        if !ends {
            state.apart.remove(session);
        } else if let Some(turn) = state.apart.get_mut(session) {
            turn.stopped.get_or_insert(now_ms);
        }
        self.show(&state);
        let running = (self.sources.ended_with_us)();
        self.keep(&mut state, running, now_ms);
        ends
    }

    pub fn tick(&self, now_ms: i64) {
        let mut state = self.state();
        if state.stopped {
            return;
        }
        let began = *state.began_ms.get_or_insert(now_ms);
        self.look(&mut state, now_ms);
        self.recount(&mut state, now_ms);
        self.show(&state);
        state.left.retain(|_, at| now_ms - *at <= WINDOW_MS);
        if !state.left.is_empty() && now_ms - began >= SETTLE_MS {
            self.go_on(&mut state, now_ms);
            self.show(&state);
        }
        let running = (self.sources.ended_with_us)();
        self.keep(&mut state, running, now_ms);
    }

    fn show(&self, state: &State) {
        if let Some(sources) = &self.apart {
            let gave_up = state.continued.iter().filter(|(_, turn)| turn.gave_up);
            sources.held.set(
                state.apart.keys().cloned().collect(),
                gave_up
                    .map(|(session, turn)| (session.clone(), turn.at))
                    .collect(),
            );
        }
    }

    fn look(&self, state: &mut State, now_ms: i64) {
        let Some(sources) = self.apart.as_ref().filter(|_| !state.apart.is_empty()) else {
            return;
        };
        let State {
            left,
            apart,
            continued,
            ..
        } = state;
        apart.retain(|session, turn| {
            if let Some(asked) = turn.stopped {
                let alive = sources.alive(&turn.process);
                if alive && now_ms - asked >= FORCE_MS {
                    sources.end(&turn.process, End::Force);
                }
                return alive;
            }
            match sources.left(session, turn.since, &turn.process) {
                Left::Running => {
                    turn.at = now_ms;
                    if let Some(at) = left.get_mut(session) {
                        *at = now_ms;
                    }
                    return true;
                }
                Left::CutOff => {
                    left.entry(session.clone()).or_insert(turn.at);
                }
                Left::Finished => {
                    left.remove(session);
                    continued.remove(session);
                }
                Left::Ended => {
                    if !left.contains_key(session) {
                        continued.remove(session);
                    }
                }
            }
            false
        });
    }

    fn recount(&self, state: &mut State, now_ms: i64) {
        let said = std::mem::take(&mut *self.said());
        let State {
            left,
            apart,
            continued,
            ..
        } = state;
        continued.retain(|session, _| !said.contains(session));
        if continued.is_empty() {
            return;
        }
        let working = (self.sources.working)();
        continued.retain(|session, turn| {
            if working.contains(session) {
                turn.worked = true;
                return !turn.gave_up;
            }
            if left.contains_key(session) || apart.contains_key(session) {
                return true;
            }
            let kept_ms = if turn.gave_up { NOTED_MS } else { WINDOW_MS };
            !turn.worked && now_ms - turn.at <= kept_ms
        });
    }

    fn go_on(&self, state: &mut State, now_ms: i64) {
        if !(self.sources.enabled)() {
            state.left.clear();
            return;
        }
        if !(self.sources.can_act)() {
            return;
        }
        let State {
            left,
            apart,
            continued,
            ..
        } = state;
        left.retain(|session, _| {
            if apart.contains_key(session) {
                return true;
            }
            if (self.sources.busy)(session) {
                return false;
            }
            let times = continued.get(session).map_or(0, |turn| turn.times);
            let gave_up = times >= MOST;
            if !gave_up {
                match (self.sources.send)(session, PROMPT) {
                    Ok(true) => {}
                    Ok(false) => return false,
                    Err(_) => return true,
                }
            }
            let turn = Continued {
                times: times + u32::from(!gave_up),
                at: now_ms,
                gave_up,
                worked: false,
            };
            continued.insert(session.clone(), turn);
            false
        });
    }

    pub fn stopping(&self, now_ms: i64) {
        let mut state = self.state();
        if state.stopped {
            return;
        }
        self.recount(&mut state, now_ms);
        let running = (self.sources.working)();
        let _ = self.write(&self.kept(&state, running, now_ms));
        state.stopped = true;
    }

    fn apart_now(&self, state: &State, now_ms: i64) -> BTreeMap<String, Apart> {
        let mut turns = state.apart.clone();
        let working = self.apart.iter().flat_map(ApartSources::now);
        turns.extend(working.map(|(session, process)| {
            let before = state.written.apart.get(&session);
            let since = before
                .filter(|turn| turn.process == process)
                .map_or(now_ms, |turn| turn.since);
            let turn = Apart {
                at: now_ms,
                since,
                process,
                stopped: None,
            };
            (session, turn)
        }));
        turns
    }

    fn kept(&self, state: &State, running: Vec<String>, now_ms: i64) -> Kept {
        let mut turns = state.left.clone();
        turns.extend(running.into_iter().map(|session| (session, now_ms)));
        Kept {
            turns,
            apart: self.apart_now(state, now_ms),
            continued: state.continued.clone(),
            held: state.apart.keys().cloned().collect(),
        }
    }

    fn keep(&self, state: &mut State, running: Vec<String>, now_ms: i64) {
        let kept = self.kept(state, running, now_ms);
        if kept.same_as(&state.written) {
            return;
        }
        if self.write(&kept).is_ok() {
            state.written = kept;
        }
    }

    fn write(&self, kept: &Kept) -> std::io::Result<()> {
        if kept.is_empty() {
            return match std::fs::remove_file(&self.file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let temp = self.file.with_extension("tmp");
        std::fs::write(&temp, serde_json::to_vec(kept)?)?;
        std::fs::rename(&temp, &self.file)
    }
}

#[cfg(test)]
#[path = "restart_turns_tests.rs"]
mod tests;
