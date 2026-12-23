use super::wake::Nudge;
use crate::sessions::{Agent, AgentGroup, AgentTarget};
use crate::settings::Settings;
use crate::transcript::locate::successor;
use std::collections::{HashMap, HashSet};
use std::time::UNIX_EPOCH;

pub const PROMPT: &str =
    "The network dropped and cut off your last reply. Continue where you stopped.";
pub const KEY: &str = "continueAfterNetworkLoss";
pub const WINDOW_MS: i64 = 2 * 60 * 60 * 1000;
pub const WAITS_MS: [i64; 7] = [
    20_000, 60_000, 120_000, 300_000, 600_000, 900_000, 1_800_000,
];

const WORKED_MS: i64 = 10 * 60 * 1000;
const STOPPED: &str = "Stopped";

pub fn enabled(settings: &Settings) -> bool {
    settings.get_bool(KEY).unwrap_or(true)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    pub id: String,
    pub at_ms: i64,
    pub worked_at_ms: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    modified_ms: i64,
    len: u64,
}

#[derive(Debug)]
struct Seen {
    file: String,
    stamp: Stamp,
    cut: Option<Cut>,
}

#[derive(Debug, Default)]
pub struct CutReader {
    read: HashMap<String, Seen>,
}

impl CutReader {
    pub fn cut_of(&mut self, agent: &Agent, now_ms: i64) -> Option<Cut> {
        let path = agent.transcript_path.as_deref()?;
        let file = successor(path, &agent.name).unwrap_or_else(|| path.to_string());
        let meta = std::fs::metadata(&file).ok()?;
        let since = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        let stamp = Stamp {
            modified_ms: i64::try_from(since.as_millis()).ok()?,
            len: meta.len(),
        };
        if now_ms - stamp.modified_ms > WINDOW_MS {
            self.read.remove(path);
            return None;
        }
        let known = self.read.get(path);
        if let Some(seen) = known.filter(|s| s.stamp == stamp && s.file == file) {
            return seen.cut.clone();
        }
        let cut = crate::transcript::errors::network_cut_in_file(&file).map(|cut| Cut {
            id: cut.id,
            at_ms: cut.at_ms.unwrap_or(stamp.modified_ms),
            worked_at_ms: cut.worked_at_ms,
        });
        let seen = Seen {
            file,
            stamp,
            cut: cut.clone(),
        };
        self.read.insert(path.to_string(), seen);
        cut
    }

    pub fn keep_only(&mut self, agents: &[Agent]) {
        let shown: HashSet<&str> = agents
            .iter()
            .filter_map(|a| a.transcript_path.as_deref())
            .collect();
        self.read.retain(|path, _| shown.contains(path.as_str()));
    }
}

#[derive(Clone, Debug)]
struct Told {
    cut: Option<String>,
    at_ms: i64,
    times: usize,
}

#[derive(Debug, Default)]
pub struct NetworkResumer {
    down: bool,
    back_at_ms: i64,
    told: HashMap<String, Told>,
    told_after_sleep: HashSet<String>,
}

impl NetworkResumer {
    pub fn check(
        &mut self,
        agents: &[Agent],
        now_ms: i64,
        connected: bool,
        cut_of: &mut dyn FnMut(&Agent) -> Option<Cut>,
    ) -> Vec<Nudge> {
        if !connected {
            self.down = true;
            return Vec::new();
        }
        if std::mem::take(&mut self.down) {
            self.back_at_ms = now_ms;
        }
        self.told.retain(|id, told| {
            now_ms - told.at_ms <= 2 * WINDOW_MS && agents.iter().any(|a| a.id == *id)
        });
        let mut nudges = Vec::new();
        for agent in agents.iter().filter(|a| may_go_on(a)) {
            let AgentTarget::Job(job_id) = &agent.target else {
                continue;
            };
            let Some(cut) = cut_of(agent).filter(|cut| now_ms - cut.at_ms <= WINDOW_MS) else {
                continue;
            };
            if self.told_after_sleep.contains(&cut.id) {
                continue;
            }
            let last = self.told.get(&agent.id);
            if last.is_some_and(|told| told.cut.as_ref() == Some(&cut.id)) {
                continue;
            }
            let times = last
                .filter(|told| {
                    let worked = cut.worked_at_ms.is_some_and(|at| at > told.at_ms);
                    !worked || cut.at_ms - told.at_ms < WORKED_MS
                })
                .map_or(0, |told| told.times);
            let Some(wait) = WAITS_MS.get(times) else {
                continue;
            };
            let missed_at = last
                .filter(|told| told.cut.is_none())
                .map(|told| told.at_ms);
            let since = cut.at_ms.max(self.back_at_ms);
            if now_ms - missed_at.map_or(since, |at| since.max(at)) < *wait {
                continue;
            }
            let told = Told {
                cut: Some(cut.id.clone()),
                at_ms: now_ms,
                times: times + 1,
            };
            self.told.insert(agent.id.clone(), told);
            nudges.push(Nudge {
                agent_id: agent.id.clone(),
                job_id: job_id.clone(),
                text: PROMPT.to_string(),
                cut: cut.id,
            });
        }
        nudges
    }

    pub fn told_after_sleep(&mut self, cut: &str) {
        self.told_after_sleep.insert(cut.to_string());
    }

    pub fn not_told(&mut self, agent_id: &str) {
        if let Some(told) = self.told.get_mut(agent_id) {
            told.cut = None;
        }
    }
}

fn may_go_on(agent: &Agent) -> bool {
    agent.group != AgentGroup::Working && agent.label != STOPPED
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod tests;
