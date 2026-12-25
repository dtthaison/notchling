use crate::layout::Layout;
use crate::left_turns::{ApartSources, Left, LeftTurns};
use crate::outbox_ops::Ahead;
use notchling_engine::delegate::claude_jobs::Proc;
use notchling_engine::settings::Settings;
use notchling_engine::tools::notchling_agent::list::ROW_PREFIX;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

pub const KEY: &str = "continueAfterRestart";
pub const FILE: &str = "turns-running.json";
pub const PROMPT: &str = "Notchling restarted while you worked, and that cut off your turn. Check what is already done, then continue where you left off.";
pub const WINDOW_MS: i64 = 30 * 60 * 1000;
const BEAT_MS: i64 = 60 * 1000;
const SETTLE_MS: i64 = 5 * 1000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Kept {
    turns: BTreeMap<String, i64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    apart: BTreeMap<String, Apart>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Apart {
    at: i64,
    since: i64,
    process: Proc,
}

impl Kept {
    fn same_as(&self, before: &Kept) -> bool {
        self.turns.len() == before.turns.len()
            && self.apart.len() == before.apart.len()
            && self.turns.iter().all(|(session, at)| {
                let old = before.turns.get(session);
                old.is_some_and(|old| at - old < BEAT_MS)
            })
            && self.apart.iter().all(|(session, turn)| {
                let old = before.apart.get(session);
                old.is_some_and(|old| old.process == turn.process && turn.at - old.at < BEAT_MS)
            })
    }
}

type Turns = Box<dyn Fn() -> Vec<String> + Send + Sync>;
type Sender = Box<dyn Fn(&str, &str) -> Result<(), String> + Send + Sync>;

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
    written: Kept,
    began_ms: Option<i64>,
    stopped: bool,
}

pub struct RestartTurns {
    file: PathBuf,
    sources: TurnSources,
    apart: Option<ApartSources>,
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
            state: Mutex::new(State {
                left: written.turns.clone(),
                apart: BTreeMap::new(),
                written,
                began_ms: None,
                stopped: false,
            }),
        }
    }

    pub fn with_apart(mut self, apart: ApartSources) -> RestartTurns {
        {
            let mut state = self.state();
            state.apart = state.written.apart.clone();
            apart.held.set(state.apart.keys().cloned().collect());
        }
        self.apart = Some(apart);
        self
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn left_running(&self) -> Arc<LeftTurns> {
        let held = self.apart.as_ref().map(|apart| apart.held.clone());
        held.unwrap_or_default()
    }

    pub fn working(&self) -> Vec<String> {
        (self.sources.working)()
    }

    pub fn tick(&self, now_ms: i64) {
        let mut state = self.state();
        if state.stopped {
            return;
        }
        let began = *state.began_ms.get_or_insert(now_ms);
        self.look(&mut state, now_ms);
        state.left.retain(|_, at| now_ms - *at <= WINDOW_MS);
        if !state.left.is_empty() && now_ms - began >= SETTLE_MS {
            self.go_on(&mut state);
        }
        let running = (self.sources.ended_with_us)();
        self.keep(&mut state, running, now_ms);
    }

    fn look(&self, state: &mut State, now_ms: i64) {
        let Some(sources) = self.apart.as_ref().filter(|_| !state.apart.is_empty()) else {
            return;
        };
        let State { left, apart, .. } = state;
        apart.retain(|session, turn| {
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
                Left::Ended => {}
            }
            false
        });
        sources.held.set(apart.keys().cloned().collect());
    }

    fn go_on(&self, state: &mut State) {
        if !(self.sources.enabled)() {
            state.left.clear();
            return;
        }
        if !(self.sources.can_act)() {
            return;
        }
        let State { left, apart, .. } = state;
        left.retain(|session, _| {
            apart.contains_key(session)
                || (!(self.sources.busy)(session) && (self.sources.send)(session, PROMPT).is_err())
        });
    }

    pub fn stopping(&self, now_ms: i64) {
        let mut state = self.state();
        if state.stopped {
            return;
        }
        let running = (self.sources.working)();
        let mut turns = state.left.clone();
        turns.extend(running.into_iter().map(|session| (session, now_ms)));
        let apart = self.apart_now(&state, now_ms);
        let _ = self.write(&Kept { turns, apart });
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
            };
            (session, turn)
        }));
        turns
    }

    fn keep(&self, state: &mut State, running: Vec<String>, now_ms: i64) {
        let mut turns = state.left.clone();
        turns.extend(running.into_iter().map(|session| (session, now_ms)));
        let apart = self.apart_now(state, now_ms);
        let kept = Kept { turns, apart };
        if kept.same_as(&state.written) {
            return;
        }
        if self.write(&kept).is_ok() {
            state.written = kept;
        }
    }

    fn write(&self, kept: &Kept) -> std::io::Result<()> {
        if kept.turns.is_empty() && kept.apart.is_empty() {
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
