use super::wake::Nudge;
use crate::sessions::{Agent, AgentGroup, AgentTarget};
use crate::settings::Settings;
use std::collections::{HashMap, HashSet};
use std::time::UNIX_EPOCH;

pub const PROMPT: &str =
    "The network dropped and cut off your last reply. Continue where you stopped.";
pub const KEY: &str = "continueAfterNetworkLoss";
pub const WINDOW_MS: i64 = 2 * 60 * 60 * 1000;
pub const WAITS_MS: [i64; 7] = [
    20_000, 60_000, 120_000, 300_000, 600_000, 900_000, 1_800_000,
];

pub fn enabled(settings: &Settings) -> bool {
    settings.get_bool(KEY).unwrap_or(true)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    pub id: String,
    pub at_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    modified_ms: i64,
    len: u64,
}

#[derive(Debug, Default)]
pub struct CutReader {
    read: HashMap<String, (Stamp, Option<Cut>)>,
}

impl CutReader {
    pub fn cut_of(&mut self, agent: &Agent, now_ms: i64) -> Option<Cut> {
        let path = agent.transcript_path.as_deref()?;
        let meta = std::fs::metadata(path).ok()?;
        let since = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        let stamp = Stamp {
            modified_ms: i64::try_from(since.as_millis()).ok()?,
            len: meta.len(),
        };
        if now_ms - stamp.modified_ms > WINDOW_MS {
            self.read.remove(path);
            return None;
        }
        if let Some((_, cut)) = self.read.get(path).filter(|(at, _)| *at == stamp) {
            return cut.clone();
        }
        let cut = crate::transcript::errors::network_cut_in_file(path).map(|(id, at)| Cut {
            id,
            at_ms: at.unwrap_or(stamp.modified_ms),
        });
        self.read.insert(path.to_string(), (stamp, cut.clone()));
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

#[derive(Debug, Default)]
pub struct NetworkResumer {
    down: bool,
    back_at_ms: i64,
    handled: HashSet<String>,
    tries: HashMap<String, usize>,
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
        self.tries
            .retain(|id, _| agents.iter().any(|a| a.id == *id));
        let mut nudges = Vec::new();
        for agent in agents.iter().filter(|a| a.group != AgentGroup::Working) {
            let AgentTarget::Job(job_id) = &agent.target else {
                continue;
            };
            let Some(cut) = cut_of(agent) else {
                self.tries.remove(&agent.id);
                continue;
            };
            if self.handled.contains(&cut.id) || now_ms - cut.at_ms > WINDOW_MS {
                continue;
            }
            let tried = self.tries.get(&agent.id).copied().unwrap_or(0);
            let Some(wait) = WAITS_MS.get(tried) else {
                continue;
            };
            if now_ms - cut.at_ms.max(self.back_at_ms) < *wait {
                continue;
            }
            self.handled.insert(cut.id);
            self.tries.insert(agent.id.clone(), tried + 1);
            nudges.push(Nudge {
                agent_id: agent.id.clone(),
                job_id: job_id.clone(),
                text: PROMPT.to_string(),
            });
        }
        nudges
    }
}

#[cfg(test)]
#[path = "network_tests.rs"]
mod tests;
