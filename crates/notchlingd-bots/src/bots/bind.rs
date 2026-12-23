use crate::bots_dispatch::Dispatcher;
use crate::bots_ops::BotsOps;
use crate::vault_caller::Processes;
use notchling_local_api::{AgentIdentity, Caller, Tier};
use notchling_work::bots::{BotStore, RunSession};
use std::sync::{Arc, Mutex};

pub const ANCESTORS_DEPTH: usize = 32;
pub const BINDINGS_PER_RUN: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub session: String,
    pub tool: String,
    pub pid: Option<u32>,
    pub started: Option<u64>,
}

pub type Bindings = Arc<Mutex<Vec<Binding>>>;

pub trait LiveRuns: Send + Sync {
    fn live(&self) -> Vec<(String, Vec<Binding>)>;
}

impl LiveRuns for Dispatcher {
    fn live(&self) -> Vec<(String, Vec<Binding>)> {
        self.live_bindings()
    }
}

pub(crate) fn note_binding(
    bindings: &Bindings,
    store: &BotStore,
    run: &str,
    binding: Binding,
    now: i64,
) -> bool {
    let row = RunSession {
        run: run.to_string(),
        session: binding.session.clone(),
        tool: binding.tool.clone(),
        pid: binding.pid,
        bound: now,
    };
    {
        let mut list = bindings.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = list.iter().position(|b| b.session == binding.session) {
            list[at] = binding;
        } else if list.len() >= BINDINGS_PER_RUN {
            return false;
        } else {
            list.push(binding);
        }
    }
    let _ = store.record_run_session(&row);
    true
}

fn ancestors(processes: &dyn Processes, pid: u32) -> Vec<u32> {
    let mut chain = vec![pid];
    let mut at = pid;
    while chain.len() < ANCESTORS_DEPTH {
        match processes.parent(at) {
            Some(parent) if parent > 1 && !chain.contains(&parent) => {
                chain.push(parent);
                at = parent;
            }
            _ => break,
        }
    }
    chain
}

pub(crate) fn is_bound(
    processes: &dyn Processes,
    identity: &AgentIdentity,
    pid: Option<u32>,
    bindings: &[Binding],
) -> bool {
    let tool = identity.tool.name();
    if let (true, Some(session)) = (identity.verified, identity.session.as_deref()) {
        if bindings
            .iter()
            .any(|b| b.session == session && b.tool == tool)
        {
            return true;
        }
    }
    let Some(pid) = pid else {
        return false;
    };
    let chain = ancestors(processes, pid);
    bindings.iter().any(|b| {
        let Some(root) = b.pid else {
            return false;
        };
        chain.contains(&root)
            && match b.started {
                Some(started) => processes.start_time(root) == Some(started),
                None => true,
            }
    })
}

pub(crate) fn run_holding(
    live: &dyn LiveRuns,
    processes: &dyn Processes,
    store: &BotStore,
    identity: &AgentIdentity,
    pid: Option<u32>,
    item: &str,
    now: i64,
) -> Option<String> {
    let lease = store.lease(item).ok().flatten()?;
    if lease.expires <= now {
        return None;
    }
    let runs = live.live();
    let (run, bindings) = runs.iter().find(|(run, _)| *run == lease.holder)?;
    is_bound(processes, identity, pid, bindings).then(|| run.clone())
}

impl BotsOps {
    pub fn bind_live(&self, live: Arc<dyn LiveRuns>) {
        let _ = self.live.set(live);
    }

    pub fn bind_processes(&self, processes: Arc<dyn Processes>) {
        let _ = self.processes.set(processes);
    }

    pub(crate) fn holds_lease(&self, caller: &Caller, item: &str) -> bool {
        if caller.tier == Tier::App {
            return true;
        }
        let Some(live) = self.live.get() else {
            return false;
        };
        let identity = self.consent.who(caller);
        let system = crate::vault_caller::SystemProcesses;
        let processes: &dyn Processes = match self.processes.get() {
            Some(p) => p.as_ref(),
            None => &system,
        };
        run_holding(
            live.as_ref(),
            processes,
            &self.store,
            &identity,
            caller.pid,
            item,
            self.now(),
        )
        .is_some()
    }
}

#[cfg(any(test, feature = "testkit"))]
#[derive(Default)]
pub struct FakeLive(Mutex<Vec<(String, Vec<Binding>)>>);

#[cfg(test)]
impl FakeLive {
    pub(crate) fn bind(&self, run: &str, binding: Binding) {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match all.iter_mut().find(|(r, _)| r == run) {
            Some((_, list)) => list.push(binding),
            None => all.push((run.to_string(), vec![binding])),
        }
    }

    pub(crate) fn end(&self, run: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|(r, _)| r != run);
    }
}

#[cfg(any(test, feature = "testkit"))]
impl LiveRuns for FakeLive {
    fn live(&self) -> Vec<(String, Vec<Binding>)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(test)]
#[path = "bind_tests.rs"]
mod tests;
