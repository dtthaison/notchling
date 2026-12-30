use super::{CodexRuns, State};
use crate::tools::codex::process::ToolProcess;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct UnnamedStarts {
    next: u64,
    held: HashMap<u64, Option<Arc<dyn ToolProcess>>>,
}

pub(super) struct Unnamed {
    runs: CodexRuns,
    key: u64,
}

impl Unnamed {
    pub(super) fn note(&self, process: &Arc<dyn ToolProcess>) {
        let held = Some(process.clone());
        self.runs.state().unnamed.held.insert(self.key, held);
        if self.runs.inner.closing.load(Ordering::SeqCst) {
            process.interrupt();
        }
    }
}

impl Drop for Unnamed {
    fn drop(&mut self) {
        self.runs.state().unnamed.held.remove(&self.key);
        self.runs.inner.idle_cv.notify_all();
    }
}

impl State {
    pub(super) fn has_private(&self) -> bool {
        !self.reserved_private.is_empty()
            || !self.unnamed.held.is_empty()
            || self.running.values().any(|live| live.private_lease)
    }

    fn private_processes(&self) -> Vec<Arc<dyn ToolProcess>> {
        let named = self.running.values().filter(|live| live.private_lease);
        named
            .map(|live| live.process.clone())
            .chain(self.unnamed.held.values().flatten().cloned())
            .collect()
    }
}

impl CodexRuns {
    pub(super) fn hold_unnamed(&self) -> Unnamed {
        let mut state = self.state();
        let key = state.unnamed.next;
        state.unnamed.next += 1;
        state.unnamed.held.insert(key, None);
        drop(state);
        Unnamed {
            runs: self.clone(),
            key,
        }
    }

    pub fn close_and_wait(&self, wait: Duration) {
        self.stop_waiting();
        self.stop_all();
        let unnamed: Vec<Arc<dyn ToolProcess>> = self
            .state()
            .unnamed
            .held
            .values()
            .flatten()
            .cloned()
            .collect();
        for process in unnamed {
            process.interrupt();
        }
        let until = Instant::now() + wait;
        let kill_at = Instant::now() + wait / 2;
        let mut killed = false;
        let mut state = self.state();
        while state.has_private() {
            let now = Instant::now();
            let Some(left) = until.checked_duration_since(now) else {
                break;
            };
            if !killed && now >= kill_at {
                killed = true;
                let processes = state.private_processes();
                drop(state);
                for process in processes {
                    process.kill();
                }
                state = self.state();
                continue;
            }
            let step = if killed {
                left
            } else {
                kill_at.saturating_duration_since(now).min(left)
            };
            let (next, _) = self
                .inner
                .idle_cv
                .wait_timeout(state, step)
                .unwrap_or_else(|e| e.into_inner());
            state = next;
        }
    }
}
