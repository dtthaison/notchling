use crate::bots_merge::Clock;
use crate::bots_recipe::CancelToken;
use crate::bots_verify::{Ran, ReproError, ReproRequest, Reproducer};
use notchling_work::bots::BotStore;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const QUOTA_KIND: &str = "reproductions";
pub const PER_PROJECT: usize = 1;
pub const AT_ONCE: usize = 2;
pub const WALL: Duration = Duration::from_secs(20 * 60);
const TICK: Duration = Duration::from_millis(200);

pub struct CappedReproducer {
    inner: Arc<dyn Reproducer>,
    store: Arc<BotStore>,
    now: Clock,
    running: Arc<Mutex<Vec<String>>>,
    wall: Duration,
}

struct Slot {
    running: Arc<Mutex<Vec<String>>>,
    project: String,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(at) = running.iter().position(|p| *p == self.project) {
            running.remove(at);
        }
    }
}

pub fn quota_key(project: &str) -> String {
    format!("repro:{project}")
}

impl CappedReproducer {
    pub fn new(inner: Arc<dyn Reproducer>, store: Arc<BotStore>, now: Clock) -> CappedReproducer {
        CappedReproducer {
            inner,
            store,
            now,
            running: Arc::new(Mutex::new(Vec::new())),
            wall: WALL,
        }
    }

    pub fn with_wall(mut self, wall: Duration) -> CappedReproducer {
        self.wall = wall;
        self
    }

    fn slot(&self, project: &str) -> Option<Slot> {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let mine = running.iter().filter(|p| *p == project).count();
        if mine >= PER_PROJECT || running.len() >= AT_ONCE {
            return None;
        }
        running.push(project.to_string());
        Some(Slot {
            running: self.running.clone(),
            project: project.to_string(),
        })
    }

    fn take(&self, project: &str) -> bool {
        let cap = self
            .store
            .verify_settings(project)
            .unwrap_or_default()
            .cap(QUOTA_KIND);
        self.store
            .take_quota(&quota_key(project), QUOTA_KIND, cap, (self.now)())
            .unwrap_or(false)
    }

    fn watch(&self, parent: &CancelToken) -> (CancelToken, Arc<AtomicBool>, Sender<()>) {
        let bounded = CancelToken::new();
        let late = Arc::new(AtomicBool::new(false));
        let (done, rx) = channel::<()>();
        let (parent, child, flag, wall) =
            (parent.clone(), bounded.clone(), late.clone(), self.wall);
        let _ = std::thread::Builder::new()
            .name("nl-repro-wall".into())
            .spawn(move || {
                let started = Instant::now();
                loop {
                    if parent.is_cancelled() {
                        child.cancel();
                        return;
                    }
                    let left = wall.saturating_sub(started.elapsed());
                    if left.is_zero() {
                        flag.store(true, Ordering::SeqCst);
                        child.cancel();
                        return;
                    }
                    match rx.recv_timeout(left.min(TICK)) {
                        Ok(()) | Err(RecvTimeoutError::Disconnected) => return,
                        Err(RecvTimeoutError::Timeout) => {}
                    }
                }
            });
        (bounded, late, done)
    }
}

impl Reproducer for CappedReproducer {
    fn ready(&self) -> bool {
        self.inner.ready()
    }

    fn held(&self) -> Option<String> {
        self.inner.held()
    }

    fn reproduce(&self, request: &ReproRequest, cancel: &CancelToken) -> Result<Ran, ReproError> {
        let Some(_slot) = self.slot(&request.project) else {
            return Err(ReproError::Unavailable);
        };
        if !self.take(&request.project) {
            return Err(ReproError::Unavailable);
        }
        let (bounded, late, done) = self.watch(cancel);
        let ran = self.inner.reproduce(request, &bounded);
        drop(done);
        if late.load(Ordering::SeqCst) {
            return Err(ReproError::Failed);
        }
        ran
    }
}

#[cfg(test)]
#[path = "verify_repro_caps_tests.rs"]
mod tests;
