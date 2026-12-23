use crate::restart_turns::TurnSources;
use notchling_engine::control::network::{PROMPT, WAITS_MS, WINDOW_MS};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const WORKED_MS: i64 = 45 * 60 * 1000;
const SETTLE_MS: i64 = 5 * 1000;
const AGAIN_MS: i64 = 20 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Started,
    Ended,
    CutOff,
}

pub type Follow = Arc<dyn Fn(&str, Turn) + Send + Sync>;

pub type Mark = Box<dyn Fn(&str) -> Option<u64> + Send + Sync>;

pub struct NetworkSources {
    pub turns: TurnSources,
    pub connected: Box<dyn Fn() -> bool + Send + Sync>,
    pub mark: Mark,
}

#[derive(Clone, Copy, Debug)]
struct Cut {
    at_ms: i64,
    after_ms: i64,
    marked: bool,
    mark: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Told {
    at_ms: i64,
    times: usize,
}

#[derive(Default)]
struct State {
    down: bool,
    back_at_ms: i64,
    cuts: BTreeMap<String, Cut>,
    told: BTreeMap<String, Told>,
}

pub struct NetworkTurns {
    sources: NetworkSources,
    state: Mutex<State>,
}

impl NetworkTurns {
    pub fn new(sources: NetworkSources) -> NetworkTurns {
        NetworkTurns {
            sources,
            state: Mutex::new(State::default()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn waiting(&self) -> Vec<String> {
        self.state().cuts.keys().cloned().collect()
    }

    pub fn heard(&self, session: &str, turn: Turn, now_ms: i64) {
        let mut state = self.state();
        match turn {
            Turn::Started => {
                state.cuts.remove(session);
            }
            Turn::Ended => {
                state.cuts.remove(session);
                state.told.remove(session);
            }
            Turn::CutOff => {
                let worked = |told: &Told| now_ms - told.at_ms >= WORKED_MS;
                if state.told.get(session).is_some_and(worked) {
                    state.told.remove(session);
                }
                let cut = Cut {
                    at_ms: now_ms,
                    after_ms: now_ms,
                    marked: false,
                    mark: None,
                };
                state.cuts.insert(session.to_string(), cut);
            }
        }
    }

    pub fn tick(&self, now_ms: i64) {
        self.mark(now_ms);
        for (session, cut) in self.due(now_ms) {
            self.go_on(&session, cut, now_ms);
        }
    }

    fn mark(&self, now_ms: i64) {
        let settled = |cut: &Cut| !cut.marked && now_ms - cut.at_ms >= SETTLE_MS;
        let new: Vec<(String, i64)> = self
            .state()
            .cuts
            .iter()
            .filter(|(_, cut)| settled(cut))
            .map(|(session, cut)| (session.clone(), cut.at_ms))
            .collect();
        for (session, at_ms) in new {
            let mark = (self.sources.mark)(&session);
            let mut state = self.state();
            if let Some(cut) = state.cuts.get_mut(&session).filter(|c| c.at_ms == at_ms) {
                cut.marked = true;
                cut.mark = mark;
            }
        }
    }

    fn moved_on(&self, session: &str, cut: Cut) -> bool {
        (self.sources.turns.busy)(session)
            || cut
                .mark
                .is_some_and(|before| (self.sources.mark)(session).is_some_and(|now| now != before))
    }

    fn go_on(&self, session: &str, cut: Cut, now_ms: i64) {
        let moved_on = self.moved_on(session, cut);
        let (told, before) = {
            let mut state = self.state();
            if state.cuts.get(session).map(|c| c.at_ms) != Some(cut.at_ms) {
                return;
            }
            state.cuts.remove(session);
            if moved_on {
                state.told.remove(session);
                return;
            }
            let times = state.told.get(session).map_or(0, |told| told.times) + 1;
            let at_ms = now_ms;
            let told = Told { at_ms, times };
            (told, state.told.insert(session.to_string(), told))
        };
        if (self.sources.turns.send)(session, PROMPT).is_ok() {
            return;
        }
        let mut state = self.state();
        if state.told.get(session) != Some(&told) || state.cuts.contains_key(session) {
            return;
        }
        match before {
            Some(before) => state.told.insert(session.to_string(), before),
            None => state.told.remove(session),
        };
        let after_ms = now_ms + AGAIN_MS;
        let cut = Cut { after_ms, ..cut };
        state.cuts.insert(session.to_string(), cut);
    }

    fn due(&self, now_ms: i64) -> Vec<(String, Cut)> {
        let mut state = self.state();
        state.cuts.retain(|_, cut| now_ms - cut.at_ms <= WINDOW_MS);
        state
            .told
            .retain(|_, told| now_ms - told.at_ms <= WINDOW_MS);
        if state.cuts.is_empty() {
            return Vec::new();
        }
        if !(self.sources.turns.enabled)() {
            state.cuts.clear();
            return Vec::new();
        }
        if !(self.sources.connected)() {
            state.down = true;
            return Vec::new();
        }
        if std::mem::take(&mut state.down) {
            state.back_at_ms = now_ms;
        }
        if !(self.sources.turns.can_act)() {
            return Vec::new();
        }
        let State {
            back_at_ms,
            cuts,
            told,
            ..
        } = &mut *state;
        let times = |session: &str| told.get(session).map_or(0, |told| told.times);
        cuts.retain(|session, _| times(session) < WAITS_MS.len());
        cuts.iter()
            .filter(|(session, cut)| {
                let since = cut.at_ms.max(*back_at_ms);
                now_ms >= cut.after_ms.max(since + WAITS_MS[times(session)])
            })
            .map(|(session, cut)| (session.clone(), *cut))
            .collect()
    }
}

#[cfg(test)]
#[path = "network_turns_tests.rs"]
mod tests;
