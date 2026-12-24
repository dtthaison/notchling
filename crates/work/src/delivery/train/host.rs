use super::checks::CheckRun;
use super::landed::Look;
use super::types::{Eject, Flaky, Member, ReadyPull, Standing};
use crate::delivery::config::Config;
use crate::delivery::shadow::End;
use crate::github::Repo;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    NotSetUp(String),
    Unavailable(String),
    Refused(String),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HostError::NotSetUp(text) | HostError::Unavailable(text) | HostError::Refused(text) => {
                f.write_str(text)
            }
        }
    }
}

impl std::error::Error for HostError {}

pub const GONE: &str = "GitHub no longer has it, or no longer accepts it";

impl From<crate::github::Error> for HostError {
    fn from(error: crate::github::Error) -> HostError {
        use crate::github::Error;
        match error {
            Error::Status(403) | Error::Forbidden => HostError::Refused(
                "GitHub refused it: the delivery App lacks a permission, or a ruleset blocks it"
                    .into(),
            ),
            Error::Status(401) => {
                HostError::Unavailable("GitHub refused the delivery App's token".into())
            }
            Error::RateLimited(_) => {
                HostError::Unavailable("GitHub is rate limiting the delivery App: waiting".into())
            }
            Error::Refused(why) => HostError::Refused(why.into()),
            Error::NotFound | Error::Status(410 | 422) => HostError::Unavailable(GONE.into()),
            other => HostError::Unavailable(other.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Built {
    Done {
        sha: String,
        included: Vec<u64>,
        ejected: Vec<Eject>,
    },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reran {
    Started,
    Nothing(Vec<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Moved {
    Landed,
    MainMoved,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Branched {
    Head(String),
    Conflict,
}

#[derive(Clone, Copy, Debug)]
pub struct RevertPullAsk<'a> {
    pub name: &'a str,
    pub into: &'a str,
    pub head: &'a str,
    pub title: &'a str,
    pub body: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevertPull {
    pub number: u64,
    pub paths: Vec<String>,
    pub cut: bool,
}

const NO_REVERT: &str = "this train can't take a landing back";

pub trait Host: Send + Sync {
    fn main_tip(&self, repo: &Repo, branch: &str) -> Result<String, HostError>;

    fn on_main(&self, repo: &Repo, branch: &str, sha: &str) -> Result<bool, HostError>;

    fn ready(&self, repo: &Repo, config: &Config) -> Result<Vec<ReadyPull>, HostError>;

    fn pull_end(&self, _repo: &Repo, _number: u64) -> Result<End, HostError> {
        Ok(End::Open)
    }

    fn changed_lines(&self, _repo: &Repo, _number: u64) -> Option<u64> {
        None
    }

    fn check_by_app(&self, _repo: &Repo, _sha: &str, _name: &str, _app: u64) -> Option<bool> {
        None
    }

    fn approved_by_person(&self, _repo: &Repo, _config: &Config, _member: &Member) -> Option<bool> {
        None
    }

    fn revert_commit(&self, _repo: &Repo, _sha: &str, _base: &str) -> Result<String, HostError> {
        Err(HostError::NotSetUp(NO_REVERT.into()))
    }

    fn revert_branch(
        &self,
        _repo: &Repo,
        _name: &str,
        _sha: &str,
        _start: &str,
        _undo: &str,
    ) -> Result<Branched, HostError> {
        Err(HostError::NotSetUp(NO_REVERT.into()))
    }

    fn revert_pull(&self, _repo: &Repo, _ask: &RevertPullAsk<'_>) -> Result<RevertPull, HostError> {
        Err(HostError::NotSetUp(NO_REVERT.into()))
    }

    fn build(
        &self,
        repo: &Repo,
        branch: &str,
        n: u64,
        base: &str,
        members: &[Member],
    ) -> Result<Built, HostError>;

    fn recheck(
        &self,
        repo: &Repo,
        config: &Config,
        members: &[Member],
    ) -> Result<Vec<Standing>, HostError>;

    fn checks(&self, repo: &Repo, sha: &str) -> Result<Vec<CheckRun>, HostError>;

    fn rerun(&self, repo: &Repo, sha: &str, names: &[String]) -> Result<Reran, HostError>;

    fn look(&self, repo: &Repo, sha: &str, mark: u64, names: &[String]) -> Result<Look, HostError>;

    fn rerun_since(
        &self,
        repo: &Repo,
        sha: &str,
        mark: u64,
        names: &[String],
    ) -> Result<Reran, HostError>;

    fn diagnose(&self, repo: &Repo, sha: &str, names: &[String]) -> Result<Vec<Flaky>, HostError>;

    fn fast_forward(
        &self,
        repo: &Repo,
        branch: &str,
        expect: &str,
        tested: &str,
    ) -> Result<Moved, HostError>;

    fn eject(&self, repo: &Repo, eject: &Eject) -> Result<(), HostError>;

    fn quarantine(
        &self,
        repo: &Repo,
        config: &Config,
        flaky: &[Flaky],
        now: u64,
    ) -> Result<u64, HostError>;
}

pub struct NotSetUp;

const WHY: &str =
    "the train has no GitHub side yet: the delivery App and its rulesets are not set up on this Mac";

impl Host for NotSetUp {
    fn main_tip(&self, _: &Repo, _: &str) -> Result<String, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn on_main(&self, _: &Repo, _: &str, _: &str) -> Result<bool, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn ready(&self, _: &Repo, _: &Config) -> Result<Vec<ReadyPull>, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn build(&self, _: &Repo, _: &str, _: u64, _: &str, _: &[Member]) -> Result<Built, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn recheck(&self, _: &Repo, _: &Config, _: &[Member]) -> Result<Vec<Standing>, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn checks(&self, _: &Repo, _: &str) -> Result<Vec<CheckRun>, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn rerun(&self, _: &Repo, _: &str, _: &[String]) -> Result<Reran, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn look(&self, _: &Repo, _: &str, _: u64, _: &[String]) -> Result<Look, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn rerun_since(&self, _: &Repo, _: &str, _: u64, _: &[String]) -> Result<Reran, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn diagnose(&self, _: &Repo, _: &str, _: &[String]) -> Result<Vec<Flaky>, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn fast_forward(&self, _: &Repo, _: &str, _: &str, _: &str) -> Result<Moved, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn eject(&self, _: &Repo, _: &Eject) -> Result<(), HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }

    fn quarantine(&self, _: &Repo, _: &Config, _: &[Flaky], _: u64) -> Result<u64, HostError> {
        Err(HostError::NotSetUp(WHY.into()))
    }
}
