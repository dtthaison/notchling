use notchling_engine::delegate::claude_jobs::{Pids, Proc};
use notchling_engine::sessions::{Agent, AgentGroup};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    Running,
    Ended,
    CutOff,
}

pub type Working = Box<dyn Fn() -> Vec<(String, u32)> + Send + Sync>;
pub type Look = Box<dyn Fn(&str, i64, bool) -> Left + Send + Sync>;

pub struct ApartSources {
    pub working: Working,
    pub look: Look,
    pub pids: Arc<dyn Pids>,
    pub held: Arc<LeftTurns>,
}

impl ApartSources {
    pub(crate) fn now(&self) -> Vec<(String, Proc)> {
        (self.working)()
            .into_iter()
            .map(|(row, pid)| (row, Proc::of(self.pids.as_ref(), pid)))
            .filter(|(_, process)| process.start.is_some())
            .collect()
    }

    pub(crate) fn left(&self, row: &str, since_ms: i64, process: &Proc) -> Left {
        (self.look)(row, since_ms, process.alive(self.pids.as_ref()))
    }
}

#[derive(Default)]
pub struct LeftTurns {
    rows: Mutex<BTreeSet<String>>,
}

impl LeftTurns {
    fn rows(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.rows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn holds(&self, row: &str) -> bool {
        self.rows().contains(row)
    }

    pub fn set(&self, rows: BTreeSet<String>) {
        *self.rows() = rows;
    }

    pub fn mark(&self, mut agents: Vec<Agent>) -> Vec<Agent> {
        let rows = self.rows();
        for agent in agents.iter_mut().filter(|a| rows.contains(&a.id)) {
            agent.group = AgentGroup::Working;
            agent.label = "Working".to_owned();
            agent.detail = Some(notchling_locale::chat::session_left_running().to_owned());
        }
        agents
    }
}

pub fn written_since(file: &Path, since_ms: i64) -> bool {
    std::fs::metadata(file)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .and_then(|at| i64::try_from(at.as_millis()).ok())
        .is_some_and(|at| at >= since_ms)
}
