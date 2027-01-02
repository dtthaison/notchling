use crate::bots_recipe::CancelToken;
use notchling_work::bots::review::{Findings, PartOf};
use std::collections::{HashMap, VecDeque};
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
    pub rules: Option<String>,
    pub part: Option<PartOf>,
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

    fn pick(&self) -> Option<(String, String)> {
        self.tool().map(|tool| (tool, String::new()))
    }

    fn ready(&self) -> bool {
        true
    }

    fn has_room(&self) -> bool {
        true
    }

    fn take_note(&self) -> Option<String> {
        None
    }

    fn refusals(&self) -> Option<String> {
        None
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

    fn repeated_failure(&self, _project: &str, _reason: &str, _count: u32) {}

    fn clear_failures(&self, _project: &str) {}
}

pub struct NoSetupNotices;

impl SetupNotices for NoSetupNotices {
    fn missing(&self, _what: Setup, _day: i64) {}
}

#[derive(Default)]
pub struct FakeSetupNotices {
    seen: Mutex<Vec<(Setup, i64)>>,
    repeated: Mutex<Vec<(String, String, u32)>>,
    cleared: Mutex<Vec<String>>,
}

impl FakeSetupNotices {
    pub fn seen(&self) -> Vec<(Setup, i64)> {
        lock(&self.seen).clone()
    }

    pub fn repeated(&self) -> Vec<(String, String, u32)> {
        lock(&self.repeated).clone()
    }

    pub fn cleared(&self) -> Vec<String> {
        lock(&self.cleared).clone()
    }
}

impl SetupNotices for FakeSetupNotices {
    fn missing(&self, what: Setup, day: i64) {
        lock(&self.seen).push((what, day));
    }

    fn repeated_failure(&self, project: &str, reason: &str, count: u32) {
        lock(&self.repeated).push((project.to_string(), reason.to_string(), count));
    }

    fn clear_failures(&self, project: &str) {
        lock(&self.cleared).push(project.to_string());
    }
}

pub struct FakeReviewer {
    script: Mutex<VecDeque<Result<Reviewed, ReviewError>>>,
    seen: Mutex<Vec<(u64, String)>>,
    requests: Mutex<Vec<ReviewRequest>>,
    ready: AtomicBool,
    note: Mutex<Option<String>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl FakeReviewer {
    pub fn new(script: Vec<Result<Reviewed, ReviewError>>) -> FakeReviewer {
        FakeReviewer {
            script: Mutex::new(script.into()),
            seen: Mutex::new(Vec::new()),
            requests: Mutex::new(Vec::new()),
            ready: AtomicBool::new(true),
            note: Mutex::new(None),
        }
    }

    pub fn set_ready(&self, ready: bool) {
        self.ready.store(ready, Ordering::SeqCst);
    }

    pub fn set_note(&self, note: &str) {
        *lock(&self.note) = Some(note.to_string());
    }

    pub fn requests(&self) -> Vec<ReviewRequest> {
        lock(&self.requests).clone()
    }

    pub fn calls(&self) -> Vec<(u64, String)> {
        lock(&self.seen).clone()
    }
}

impl Reviewer for FakeReviewer {
    fn ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    fn take_note(&self) -> Option<String> {
        lock(&self.note).take()
    }

    fn review(
        &self,
        request: &ReviewRequest,
        _cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        lock(&self.seen).push((request.number, request.head_sha.clone()));
        lock(&self.requests).push(request.clone());
        let mut script = lock(&self.script);
        match script.len() {
            0 => Err(ReviewError::Failed),
            1 => script.front().cloned().unwrap_or(Err(ReviewError::Failed)),
            _ => script.pop_front().unwrap_or(Err(ReviewError::Failed)),
        }
    }
}

pub type Pick = (String, String, String);

pub trait Delegate: Send + Sync {
    fn picks(&self, role: &str) -> Vec<Pick>;

    fn kept_picks(&self, role: &str) -> Vec<Pick> {
        self.picks(role)
    }

    fn allowed(&self, _pick: &Pick) -> Result<(), String> {
        Ok(())
    }

    fn refusals_of(&self, _picks: &[Pick]) -> Option<String> {
        None
    }

    fn refusals_resting(
        &self,
        picks: &[Pick],
        _resting: &dyn Fn(&Pick) -> Option<String>,
    ) -> Option<String> {
        self.refusals_of(picks)
    }

    fn ask(&self, pick: &Pick, prompt: &str, cancel: &CancelToken) -> Result<String, ReviewError>;

    fn ask_as(
        &self,
        _role: &str,
        pick: &Pick,
        prompt: &str,
        cancel: &CancelToken,
    ) -> Result<String, ReviewError> {
        self.ask(pick, prompt, cancel)
    }
}

pub fn open_or_first<D: Delegate + ?Sized>(delegate: &D, picks: Vec<Pick>) -> Option<Pick> {
    let open = picks.iter().position(|pick| delegate.allowed(pick).is_ok());
    picks.into_iter().nth(open.unwrap_or(0))
}

pub fn held_reason<D: Delegate + ?Sized>(delegate: &D, picks: &[Pick]) -> Option<String> {
    let mut first = None;
    for pick in picks {
        match delegate.allowed(pick) {
            Ok(()) => return None,
            Err(why) => first = first.or(Some(why)),
        }
    }
    first.map(|why| delegate.refusals_of(picks).unwrap_or(why))
}

#[derive(Default)]
pub struct FakeDelegate {
    picks: Mutex<HashMap<String, Vec<Pick>>>,
    replies: Mutex<VecDeque<Result<String, ReviewError>>>,
    asked: Mutex<Vec<(Pick, String)>>,
}

impl FakeDelegate {
    pub fn with_picks(self, role: &str, picks: &[Pick]) -> FakeDelegate {
        lock(&self.picks).insert(role.to_string(), picks.to_vec());
        self
    }

    pub fn reply(&self, reply: Result<String, ReviewError>) {
        lock(&self.replies).push_back(reply);
    }

    pub fn asked(&self) -> Vec<(Pick, String)> {
        lock(&self.asked).clone()
    }
}

impl Delegate for FakeDelegate {
    fn picks(&self, role: &str) -> Vec<Pick> {
        lock(&self.picks).get(role).cloned().unwrap_or_default()
    }

    fn ask(&self, pick: &Pick, prompt: &str, _cancel: &CancelToken) -> Result<String, ReviewError> {
        lock(&self.asked).push((pick.clone(), prompt.to_string()));
        lock(&self.replies)
            .pop_front()
            .unwrap_or(Err(ReviewError::Failed))
    }
}
