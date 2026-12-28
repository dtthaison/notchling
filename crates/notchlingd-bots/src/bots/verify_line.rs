use super::{lock, Spawn};
use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

pub const AT_ONCE: usize = 2;

pub type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Lane {
    running: usize,
    waiting: VecDeque<Job>,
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

    pub fn add(&self, project: &str, first: bool, job: Job) {
        {
            let mut lanes = lock(&self.lanes);
            let lane = lanes.entry(project.to_string()).or_default();
            if first {
                lane.waiting.push_front(job);
            } else {
                lane.waiting.push_back(job);
            }
            if lane.running >= AT_ONCE {
                return;
            }
            lane.running += 1;
        }
        let seat = Seat {
            lanes: self.lanes.clone(),
            project: project.to_string(),
            taken: true,
        };
        (self.spawn)(Box::new(move || seat.work()));
    }
}

struct Seat {
    lanes: Lanes,
    project: String,
    taken: bool,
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
        let job = lane.waiting.pop_front();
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
