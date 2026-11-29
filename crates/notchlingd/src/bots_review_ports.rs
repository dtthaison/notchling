use crate::bots_recipe::CancelToken;
use notchling_engine::bots::review::Findings;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewRequest {
    pub repo: String,
    pub number: u64,
    pub head_sha: String,
    pub base_ref: String,
    pub title: String,
    pub body: String,
    pub diff: String,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewed {
    pub findings: Findings,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewError {
    Limit { resets_at: i64 },
    ReplyLimit { resets_at: i64 },
    Cancelled,
    NoPick,
    Unparsable,
    Failed,
}

pub trait Reviewer: Send + Sync {
    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError>;

    fn tool(&self) -> Option<String> {
        None
    }

    fn ready(&self) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Setup {
    NoGh,
    NoAuth,
    NoPick,
    NoRepo,
}

pub trait SetupNotices: Send + Sync {
    fn missing(&self, what: Setup, day: i64);
}

pub struct NoSetupNotices;

impl SetupNotices for NoSetupNotices {
    fn missing(&self, _what: Setup, _day: i64) {}
}

#[derive(Default)]
pub struct FakeSetupNotices {
    seen: Mutex<Vec<(Setup, i64)>>,
}

impl FakeSetupNotices {
    pub fn seen(&self) -> Vec<(Setup, i64)> {
        lock(&self.seen).clone()
    }
}

impl SetupNotices for FakeSetupNotices {
    fn missing(&self, what: Setup, day: i64) {
        lock(&self.seen).push((what, day));
    }
}

pub struct FakeReviewer {
    script: Mutex<VecDeque<Result<Reviewed, ReviewError>>>,
    seen: Mutex<Vec<(u64, String)>>,
    ready: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl FakeReviewer {
    pub fn new(script: Vec<Result<Reviewed, ReviewError>>) -> FakeReviewer {
        FakeReviewer {
            script: Mutex::new(script.into()),
            seen: Mutex::new(Vec::new()),
            ready: AtomicBool::new(true),
        }
    }

    pub fn set_ready(&self, ready: bool) {
        self.ready.store(ready, Ordering::SeqCst);
    }

    pub fn calls(&self) -> Vec<(u64, String)> {
        lock(&self.seen).clone()
    }
}

impl Reviewer for FakeReviewer {
    fn ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    fn review(
        &self,
        request: &ReviewRequest,
        _cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        lock(&self.seen).push((request.number, request.head_sha.clone()));
        let mut script = lock(&self.script);
        match script.len() {
            0 => Err(ReviewError::Failed),
            1 => script.front().cloned().unwrap_or(Err(ReviewError::Failed)),
            _ => script.pop_front().unwrap_or(Err(ReviewError::Failed)),
        }
    }
}
