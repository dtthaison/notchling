use super::{lock, Key, Spawn};
use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

pub const AT_ONCE: usize = 2;

pub type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Lane {
    running: usize,
    coming: usize,
    waiting: VecDeque<(Key, Job)>,
}

impl Lane {
    fn place(&self, key: &Key) -> Option<usize> {
        let at = self.waiting.iter().position(|(own, _)| own == key)?;
        (at >= self.coming).then_some(at)
    }
}

type Lanes = Arc<Mutex<HashMap<String, Lane>>>;

pub struct Line {
    lanes: Lanes,
    spawn: Spawn,
}

impl Line {
    pub fn new(spawn: Spawn) -> Line {
        Line {
            lanes: Lanes::default(),
            spawn,
        }
    }

    pub fn add(&self, project: &str, key: Key, first: bool, job: Job) -> bool {
        let (free, now) = {
            let mut lanes = lock(&self.lanes);
            let lane = lanes.entry(project.to_string()).or_default();
            let entry = (key.clone(), job);
            if first {
                lane.waiting.push_front(entry);
            } else {
                lane.waiting.push_back(entry);
            }
            let free = lane.running < AT_ONCE;
            if free {
                lane.running += 1;
                lane.coming += 1;
            }
            (free, lane.place(&key).is_none())
        };
        if free {
            let seat = Seat {
                lanes: self.lanes.clone(),
                project: project.to_string(),
                taken: true,
                coming: true,
            };
            (self.spawn)(Box::new(move || seat.work()));
        }
        now
    }

    pub fn move_up(&self, project: &str, key: &Key) -> bool {
        let mut lanes = lock(&self.lanes);
        let Some(lane) = lanes.get_mut(project) else {
            return false;
        };
        let found = lane.place(key).and_then(|at| lane.waiting.remove(at));
        let Some(entry) = found else {
            return false;
        };
        lane.waiting.push_front(entry);
        true
    }

    pub fn take(&self, project: &str, key: &Key) -> Option<Job> {
        let mut lanes = lock(&self.lanes);
        let lane = lanes.get_mut(project)?;
        let at = lane.place(key)?;
        lane.waiting.remove(at).map(|(_, job)| job)
    }
}

struct Seat {
    lanes: Lanes,
    project: String,
    taken: bool,
    coming: bool,
}

impl Seat {
    fn work(mut self) {
        while let Some(job) = self.next() {
            let _ = catch_unwind(AssertUnwindSafe(job));
        }
    }

    fn next(&mut self) -> Option<Job> {
        let mut lanes = lock(&self.lanes);
        let lane = lanes.get_mut(&self.project)?;
        if std::mem::take(&mut self.coming) {
            lane.coming -= 1;
        }
        let job = lane.waiting.pop_front().map(|(_, job)| job);
        if job.is_none() {
            lane.running -= 1;
            self.taken = false;
        }
        job
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        if !self.taken {
            return;
        }
        let left = {
            let mut lanes = lock(&self.lanes);
            let Some(lane) = lanes.get_mut(&self.project) else {
                return;
            };
            if self.coming {
                lane.coming -= 1;
            }
            lane.running -= 1;
            if lane.running > 0 {
                return;
            }
            std::mem::take(&mut lane.waiting)
        };
        drop(left);
    }
}

#[cfg(test)]
#[path = "verify_line_tests.rs"]
mod tests;
