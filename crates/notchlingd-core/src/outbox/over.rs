use crate::outbox_courier::{running_clock, Clock};
use notchling_engine::sessions::fresh::{self, Look, Mark, Over, Watch};
use notchling_engine::sessions::{Agent, Roots};
use std::sync::{Mutex, PoisonError};

pub struct JobsOver {
    roots: Roots,
    watch: Mutex<Watch>,
    running: Clock,
}

impl JobsOver {
    pub fn new(roots: Roots) -> JobsOver {
        JobsOver {
            roots,
            watch: Mutex::default(),
            running: running_clock(),
        }
    }

    fn looking<R>(&self, then: impl FnOnce(&Look) -> R) -> R {
        let settled = |mark: &Mark| {
            let mut watch = self.watch.lock().unwrap_or_else(PoisonError::into_inner);
            watch.settled(mark, (self.running)())
        };
        then(&Look {
            process: &crate::process_facts::process,
            settled: &settled,
        })
    }

    pub fn of(&self, agent: &Agent) -> Option<Over> {
        self.looking(|look| fresh::job_over(&self.roots, look, agent))
    }

    pub fn each(&self, agents: &[Agent]) -> Vec<Option<Over>> {
        self.looking(|look| fresh::jobs_over(&self.roots, look, agents))
    }
}
