use crate::acting_ops::now_ms;
use crate::restart_turns::RestartTurns;
use notchling_engine::delegate::claude_jobs::{Pids, Proc};
use notchling_engine::sessions::{Agent, AgentGroup};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    Running,
    Finished,
    Ended,
    CutOff,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Ask,
    Force,
}

pub type Working = Box<dyn Fn() -> Vec<(String, u32)> + Send + Sync>;
pub type Look = Box<dyn Fn(&str, i64, bool) -> Left + Send + Sync>;
pub type Signal = Box<dyn Fn(u32, End) + Send + Sync>;

pub struct ApartSources {
    pub working: Working,
    pub look: Look,
    pub pids: Arc<dyn Pids>,
    pub signal: Signal,
    pub held: Arc<LeftTurns>,
    pub booted_ms: Option<i64>,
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
        (self.look)(row, since_ms, self.alive(process))
    }

    pub(crate) fn alive(&self, process: &Proc) -> bool {
        process.start.is_some() && process.alive(self.pids.as_ref())
    }

    pub(crate) fn end(&self, process: &Proc, how: End) -> bool {
        let ours = self.alive(process);
        if ours {
            (self.signal)(process.pid, how);
        }
        ours
    }
}

#[cfg(unix)]
pub fn signal_process(pid: u32, how: End) {
    let Some(pid) = libc::pid_t::try_from(pid).ok().filter(|pid| *pid > 1) else {
        return;
    };
    let signal = match how {
        End::Ask => libc::SIGINT,
        End::Force => libc::SIGKILL,
    };
    // SAFETY: these take ids and a signal number and touch no memory; the caller just checked that
    // the process is the saved one.
    unsafe {
        if libc::getpgid(pid) == pid {
            libc::killpg(pid, signal);
        } else {
            libc::kill(pid, signal);
        }
    }
}

#[cfg(not(unix))]
pub fn signal_process(_pid: u32, _how: End) {}

#[derive(Default)]
struct Rows {
    held: BTreeSet<String>,
    not_continued: BTreeMap<String, i64>,
}

#[derive(Default)]
pub struct LeftTurns {
    rows: Mutex<Rows>,
    turns: OnceLock<Weak<RestartTurns>>,
}

impl LeftTurns {
    fn rows(&self) -> MutexGuard<'_, Rows> {
        self.rows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub(crate) fn parked(&self) -> impl Sized + '_ {
        self.rows()
    }

    pub fn attach(&self, turns: &Arc<RestartTurns>) {
        let _ = self.turns.set(Arc::downgrade(turns));
    }

    pub fn holds(&self, row: &str) -> bool {
        self.rows().held.contains(row)
    }

    pub fn held(&self) -> BTreeSet<String> {
        self.rows().held.clone()
    }

    pub fn stop(&self, row: &str) -> bool {
        let turns = self.turns.get().and_then(Weak::upgrade);
        turns.is_some_and(|turns| turns.let_go(row, now_ms()))
    }

    pub(crate) fn set(&self, held: BTreeSet<String>, not_continued: BTreeMap<String, i64>) {
        *self.rows() = Rows {
            held,
            not_continued,
        };
    }

    pub fn mark(&self, mut agents: Vec<Agent>) -> Vec<Agent> {
        let rows = self.rows();
        for agent in &mut agents {
            if rows.held.contains(&agent.id) {
                agent.group = AgentGroup::Working;
                agent.label = "Working".to_owned();
                agent.detail = Some(notchling_locale::chat::session_left_running().to_owned());
            } else if (rows.not_continued.get(&agent.id)).is_some_and(|at| agent.since_ms <= *at) {
                agent.detail = Some(notchling_locale::chat::session_not_continued().to_owned());
            }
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
