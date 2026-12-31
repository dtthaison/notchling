use crate::bots_build_outside::unread;
use crate::bots_build_ports::BuildFailure;
use crate::bots_recipe::CancelToken;
use notchling_work::github::{GitHub, Page, Repo};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const GREEN_READS: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ci {
    Green,
    Red(Vec<String>),
    Pending,
}

pub trait CiRead: Send + Sync {
    fn ci(&self, repo: &str, sha: &str) -> Result<Ci, BuildFailure>;
}

pub struct GithubCi(pub Arc<dyn GitHub>);

impl CiRead for GithubCi {
    fn ci(&self, repo: &str, sha: &str) -> Result<Ci, BuildFailure> {
        let repo = Repo::parse(repo).map_err(|_| BuildFailure { reason: "repo" })?;
        match self.0.check_runs(&repo, sha, None) {
            Ok(Page::Fresh { value, .. }) => Ok(if value.green_besides_approval() {
                Ci::Green
            } else if value.failed > 0 {
                Ci::Red(value.failing)
            } else {
                Ci::Pending
            }),
            Ok(_) => Ok(Ci::Pending),
            Err(error) => Err(BuildFailure {
                reason: unread(&error).unwrap_or("ci_read"),
            }),
        }
    }
}

#[derive(Default)]
pub struct FakeCi {
    script: Mutex<VecDeque<Result<Ci, BuildFailure>>>,
    green: Mutex<bool>,
    asked: Mutex<Vec<String>>,
}

impl FakeCi {
    pub fn new() -> Arc<FakeCi> {
        Arc::new(FakeCi::default())
    }

    pub fn enqueue(&self, reply: Result<Ci, BuildFailure>) {
        self.script
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(reply);
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl CiRead for FakeCi {
    fn ci(&self, _repo: &str, sha: &str) -> Result<Ci, BuildFailure> {
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(sha.to_string());
        let next = self
            .script
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front();
        let mut green = self.green.lock().unwrap_or_else(|e| e.into_inner());
        let reply = match next {
            Some(reply) => reply,
            None if *green => Ok(Ci::Green),
            None => Err(BuildFailure {
                reason: "unscripted",
            }),
        };
        *green = reply == Ok(Ci::Green);
        reply
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CiWait {
    Green,
    Red(Vec<String>),
    Timeout,
    Cancelled,
    Unread(&'static str),
}

pub fn wait_ci(
    read: &dyn CiRead,
    repo: &str,
    sha: &str,
    cancel: &CancelToken,
    poll: Duration,
    limit: Duration,
) -> CiWait {
    let deadline = Instant::now() + limit;
    let mut greens = 0;
    loop {
        if cancel.is_cancelled() {
            return CiWait::Cancelled;
        }
        let mut late = CiWait::Timeout;
        match read.ci(repo, sha) {
            Ok(Ci::Green) => greens += 1,
            Ok(Ci::Red(names)) => return CiWait::Red(names),
            Ok(Ci::Pending) => greens = 0,
            Err(failure) => {
                greens = 0;
                late = CiWait::Unread(failure.reason);
                if matches!(failure.reason, "vault_off" | "key_not_released") {
                    return late;
                }
            }
        }
        if greens >= GREEN_READS {
            return CiWait::Green;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if greens > 0 {
            cancel.wait(poll);
        } else if left.is_zero() {
            return late;
        } else {
            cancel.wait(poll.min(left));
        }
    }
}

#[cfg(test)]
#[path = "build_ci_tests.rs"]
mod tests;
