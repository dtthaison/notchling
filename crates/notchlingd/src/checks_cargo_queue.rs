use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const DEFAULT_JOBS: usize = 1;
pub const JOBS_RANGE: (usize, usize) = (1, 4);
pub const MAX_WAITING: usize = 256;
pub const POLL: Duration = Duration::from_millis(250);
pub const ALIVE_EVERY: Duration = Duration::from_secs(2);

const LIGHT: &[&str] = &[
    "fmt",
    "version",
    "metadata",
    "locate-project",
    "help",
    "deny",
    "verify-project",
    "pkgid",
    "read-manifest",
];

pub fn clamp_jobs(n: i64) -> usize {
    n.clamp(JOBS_RANGE.0 as i64, JOBS_RANGE.1 as i64) as usize
}

fn base_of(word: &str) -> &str {
    let word = word.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | ';' | '&' | '|'));
    word.rsplit('/').next().unwrap_or(word)
}

pub fn heavy_cargo(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    for (at, word) in words.iter().enumerate() {
        let base = base_of(word);
        if let Some(sub) = base.strip_prefix("cargo-") {
            if !LIGHT.contains(&sub) {
                return true;
            }
            continue;
        }
        if base != "cargo" {
            continue;
        }
        let sub = words[at + 1..]
            .iter()
            .map(|w| w.trim_matches(|c: char| matches!(c, '"' | '\'' | '(' | ')' | ';')))
            .find(|w| !w.starts_with('+') && !w.starts_with('-') && !w.is_empty());
        match sub {
            Some(sub) if LIGHT.contains(&sub) => {}
            Some(sub) if sub.starts_with('&') || sub.starts_with('|') => {}
            None => {}
            Some(_) => return true,
        }
    }
    false
}

pub fn heavy_step(run: &[String]) -> bool {
    heavy_cargo(&run.join(" "))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub project: String,
    pub name: String,
    pub joined: Duration,
    pub started: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Running { since: Duration },
    Waiting { ahead: usize, on: String },
}

#[derive(Debug)]
pub struct Queue {
    limit: usize,
    next: u64,
    running: Vec<Entry>,
    waiting: VecDeque<Entry>,
}

impl Queue {
    pub fn new(limit: usize) -> Queue {
        Queue {
            limit: limit.clamp(JOBS_RANGE.0, JOBS_RANGE.1),
            next: 0,
            running: Vec::new(),
            waiting: VecDeque::new(),
        }
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn set_limit(&mut self, limit: usize, now: Duration) {
        self.limit = limit.clamp(JOBS_RANGE.0, JOBS_RANGE.1);
        self.promote(now);
    }

    fn promote(&mut self, now: Duration) {
        while self.running.len() < self.limit {
            let Some(mut entry) = self.waiting.pop_front() else {
                return;
            };
            entry.started = Some(now);
            self.running.push(entry);
        }
    }

    pub fn join(&mut self, project: &str, name: &str, now: Duration) -> Option<u64> {
        if self.waiting.len() >= MAX_WAITING {
            return None;
        }
        self.next += 1;
        self.waiting.push_back(Entry {
            id: self.next,
            project: project.to_string(),
            name: name.to_string(),
            joined: now,
            started: None,
        });
        self.promote(now);
        Some(self.next)
    }

    pub fn leave(&mut self, id: u64, now: Duration) -> bool {
        let before = self.running.len() + self.waiting.len();
        self.running.retain(|e| e.id != id);
        self.waiting.retain(|e| e.id != id);
        self.promote(now);
        before != self.running.len() + self.waiting.len()
    }

    pub fn place(&self, id: u64) -> Option<Place> {
        if let Some(entry) = self.running.iter().find(|e| e.id == id) {
            return Some(Place::Running {
                since: entry.started.unwrap_or(entry.joined),
            });
        }
        let at = self.waiting.iter().position(|e| e.id == id)?;
        let on = match at {
            0 => self.running.first().map(|e| e.name.clone()),
            _ => self.waiting.get(at - 1).map(|e| e.name.clone()),
        };
        Some(Place::Waiting {
            ahead: self.running.len() + at,
            on: on.unwrap_or_default(),
        })
    }

    pub fn id_of(&self, project: &str) -> Option<u64> {
        self.running
            .iter()
            .chain(self.waiting.iter())
            .find(|e| e.project == project)
            .map(|e| e.id)
    }

    #[cfg(test)]
    pub fn ran_for(&self, id: u64, now: Duration) -> Option<Duration> {
        let started = self.running.iter().find(|e| e.id == id)?.started?;
        Some(now.saturating_sub(started))
    }

    pub fn entries(&self) -> Vec<(Entry, Place)> {
        self.running
            .iter()
            .chain(self.waiting.iter())
            .filter_map(|e| self.place(e.id).map(|p| (e.clone(), p)))
            .collect()
    }
}

pub struct Lane {
    queue: Mutex<Queue>,
    signal: Condvar,
    epoch: Instant,
}

impl Default for Lane {
    fn default() -> Lane {
        Lane {
            queue: Mutex::new(Queue::new(DEFAULT_JOBS)),
            signal: Condvar::new(),
            epoch: Instant::now(),
        }
    }
}

pub struct Permit<'a> {
    lane: &'a Lane,
    id: u64,
}

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        self.lane.leave(self.id);
    }
}

impl Lane {
    fn now(&self) -> Duration {
        self.epoch.elapsed()
    }

    fn held(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn leave(&self, id: u64) {
        let now = self.now();
        self.held().leave(id, now);
        self.signal.notify_all();
    }

    pub fn acquire(
        &self,
        project: &str,
        name: &str,
        limit: &dyn Fn() -> usize,
        wanted: &dyn Fn() -> bool,
    ) -> Option<Permit<'_>> {
        let id = {
            let n = limit();
            let now = self.now();
            let mut queue = self.held();
            queue.set_limit(n, now);
            queue.join(project, name, now)?
        };
        loop {
            let n = limit();
            let keep = wanted();
            let now = self.now();
            let mut queue = self.held();
            queue.set_limit(n, now);
            if !keep {
                queue.leave(id, now);
                drop(queue);
                self.signal.notify_all();
                return None;
            }
            if matches!(queue.place(id), Some(Place::Running { .. })) {
                return Some(Permit { lane: self, id });
            }
            queue.place(id)?;
            let _ = self
                .signal
                .wait_timeout(queue, POLL)
                .unwrap_or_else(|e| e.into_inner());
        }
    }

    pub fn place_of(&self, project: &str) -> Option<Place> {
        let queue = self.held();
        let id = queue.id_of(project)?;
        queue.place(id)
    }

    pub fn snapshot(&self) -> Value {
        let now = self.now();
        let queue = self.held();
        let ms = |d: Duration| d.as_millis() as u64;
        let mut running = Vec::new();
        let mut waiting = Vec::new();
        for (entry, place) in queue.entries() {
            match place {
                Place::Running { since } => running.push(json!({
                    "project": entry.project,
                    "name": entry.name,
                    "ranMs": ms(now.saturating_sub(since)),
                })),
                Place::Waiting { ahead, on } => waiting.push(json!({
                    "project": entry.project,
                    "name": entry.name,
                    "position": ahead - queue.running.len() + 1,
                    "waitingFor": on,
                    "waitedMs": ms(now.saturating_sub(entry.joined)),
                })),
            }
        }
        json!({"limit": queue.limit(), "running": running, "waiting": waiting})
    }
}

#[cfg(test)]
#[path = "checks_cargo_queue_tests.rs"]
mod checks_cargo_queue_tests;
