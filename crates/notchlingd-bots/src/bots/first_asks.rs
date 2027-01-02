use notchling_engine::delegate::deps::Deps;
use notchling_engine::transcript::util::now_secs;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

const AFTER_A_PICK: f64 = 3_600.0;
const AFTER_A_WAIT: f64 = 86_400.0;

struct First {
    at: f64,
    heard: f64,
    open: bool,
}

#[derive(Default)]
pub struct FirstAsks(Mutex<HashMap<String, First>>);

impl FirstAsks {
    fn kept(&self) -> MutexGuard<'_, HashMap<String, First>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn of(&self, job: &str, now: f64) -> Option<f64> {
        let mut kept = self.kept();
        kept.retain(|_, first| {
            let keep = match first.open {
                true => AFTER_A_PICK,
                false => AFTER_A_WAIT,
            };
            now - first.heard < keep
        });
        kept.get(job).map(|first| first.at)
    }

    pub fn waits(&self, job: &str, since: f64, now: f64) {
        let mut kept = self.kept();
        let first = kept.entry(job.to_string()).or_insert(First {
            at: since.floor(),
            heard: now,
            open: false,
        });
        (first.heard, first.open) = (now, false);
    }

    pub fn opens(&self, job: &str, now: f64) {
        if let Some(first) = self.kept().get_mut(job).filter(|first| !first.open) {
            (first.heard, first.open) = (now, true);
        }
    }

    pub fn flag(&self, job: &str, now: f64) -> Vec<String> {
        match self.of(job, now) {
            Some(since) => vec!["--waiting-since".to_string(), format!("{since:.0}")],
            None => Vec::new(),
        }
    }

    pub fn asking<T>(
        &self,
        job: &str,
        deps: &Deps,
        ask: impl FnOnce(&Deps) -> T,
        none: impl FnOnce(&T) -> bool,
    ) -> T {
        if !deps.new_choice {
            return ask(deps);
        }
        let now = clock(deps);
        let mut deps = deps.clone();
        deps.asked.waiting_since = self.of(job, now);
        let said = ask(&deps);
        match none(&said) {
            true => self.waits(job, now, now),
            false => self.opens(job, now),
        }
        said
    }
}

pub fn clock(deps: &Deps) -> f64 {
    let source = deps.quota.as_ref();
    source.map_or_else(now_secs, |source| source.now())
}

#[cfg(test)]
#[path = "first_asks_tests.rs"]
mod tests;
