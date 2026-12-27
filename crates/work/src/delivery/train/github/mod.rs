mod gate;
mod notify;
mod post;
mod pulls;
mod quarantine;
mod refs;
mod revert;
mod runs;

pub use gate::gate_app;

#[cfg(test)]
mod fake;
#[cfg(test)]
mod gate_tests;
#[cfg(test)]
mod notify_tests;
#[cfg(test)]
mod post_tests;
#[cfg(test)]
mod pulls_tests;
#[cfg(test)]
mod quarantine_tests;
#[cfg(test)]
mod reading_tests;
#[cfg(test)]
mod refs_tests;
#[cfg(test)]
mod revert_tests;
#[cfg(test)]
mod runs_look_tests;
#[cfg(test)]
mod runs_tests;

use super::checks::CheckRun;
use super::gates::{Changes, GatePost, GatePull, Gates, Open, Standings};
use super::host::{Branched, Built, Host, HostError, Moved, Reran, RevertPull, RevertPullAsk};
use super::landed::Look;
use super::types::{Eject, Flaky, Member, ReadyPull, Standing};
use crate::delivery::config::Config;
use crate::delivery::shadow::End;
use crate::github::write::{repo_path, AppClient, Token, WriteTransport};
use crate::github::{Error, ReadTokens, Repo};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

const KEEP_FOR: Duration = Duration::from_secs(60);
const PER_PAGE: u32 = 100;
pub(super) const TOO_MANY: &str = "GitHub has more entries here than the train reads safely";

pub trait Jwt: Send + Sync {
    fn jwt(&self, repo: &Repo) -> Result<Zeroizing<String>, HostError>;
}

pub struct GithubHost {
    app: AppClient,
    poster: AppClient,
    jwt: Arc<dyn Jwt>,
    reads_only: bool,
    lacks: Option<&'static str>,
}

enum NoToken {
    GitHub(Error),
    Host(HostError),
}

impl From<Error> for NoToken {
    fn from(error: Error) -> NoToken {
        NoToken::GitHub(error)
    }
}

const READS_ONLY: &str = "this GitHub client only reads";

pub const READS_OF_RESULTS: [&str; 2] = ["checks", "statuses"];

fn read_only(results: &[&str]) -> Value {
    let mut asked = json!({
        "contents": "read",
        "pull_requests": "read",
        "issues": "read",
        "metadata": "read",
    });
    for name in READS_OF_RESULTS
        .iter()
        .filter(|name| results.contains(name))
    {
        asked[*name] = json!("read");
    }
    asked
}

pub(super) struct Api<'a> {
    app: &'a AppClient,
    token: Arc<Token>,
    repo: &'a Repo,
}

impl Api<'_> {
    pub(super) fn call(
        &self,
        method: &'static str,
        tail: &str,
        body: Option<&Value>,
    ) -> Result<Value, Error> {
        self.app
            .request(&self.token, method, &repo_path(self.repo, tail), body)
    }

    pub(super) fn get(&self, tail: &str) -> Result<Value, Error> {
        self.call("GET", tail, None)
    }

    fn fetch(&self, tail: &str, key: Option<&str>, max: u32) -> Result<(Vec<Value>, bool), Error> {
        let joint = if tail.contains('?') { '&' } else { '?' };
        let mut rows = Vec::new();
        let mut more = false;
        for page in 1..=max {
            let answer = self.get(&format!("{tail}{joint}per_page={PER_PAGE}&page={page}"))?;
            let list = match key {
                Some(key) => answer.get(key).cloned().unwrap_or(Value::Null),
                None => answer,
            };
            let Value::Array(items) = list else {
                return Err(Error::Unreadable("a GitHub list"));
            };
            let full = items.len() >= PER_PAGE as usize;
            rows.extend(items);
            more = full;
            if !full {
                break;
            }
        }
        Ok((rows, more))
    }

    pub(super) fn pages(
        &self,
        tail: &str,
        key: Option<&str>,
        max: u32,
    ) -> Result<Vec<Value>, Error> {
        Ok(self.fetch(tail, key, max)?.0)
    }

    pub(super) fn pages_all(
        &self,
        tail: &str,
        key: Option<&str>,
        max: u32,
    ) -> Result<Vec<Value>, HostError> {
        let (rows, more) = self.fetch(tail, key, max)?;
        if more {
            return Err(HostError::Unavailable(TOO_MANY.into()));
        }
        Ok(rows)
    }

    pub(super) fn repo(&self) -> &Repo {
        self.repo
    }
}

impl GithubHost {
    pub fn new(transport: Arc<dyn WriteTransport>, jwt: Arc<dyn Jwt>) -> GithubHost {
        let permissions = json!({
            "contents": "write",
            "pull_requests": "write",
            "issues": "write",
            "checks": "read",
            "statuses": "write",
            "actions": "write",
        });
        let posting = json!({
            "contents": "read",
            "pull_requests": "read",
            "checks": "write",
        });
        GithubHost {
            app: AppClient::new(transport.clone()).with_permissions(permissions),
            poster: AppClient::new(transport).with_permissions(posting),
            jwt,
            reads_only: false,
            lacks: None,
        }
    }

    pub fn reading(
        transport: Arc<dyn WriteTransport>,
        jwt: Arc<dyn Jwt>,
        results: &[&str],
    ) -> GithubHost {
        GithubHost {
            app: AppClient::new(transport.clone()).with_permissions(read_only(results)),
            poster: AppClient::new(transport).with_permissions(read_only(results)),
            jwt,
            reads_only: true,
            lacks: Some(if results.is_empty() {
                notchling_locale::delivery::shadow_app_needs_basics()
            } else {
                notchling_locale::delivery::shadow_app_needs_results()
            }),
        }
    }

    pub fn with_gate(mut self, gate: Arc<dyn notchling_engine::forge::permission::Gate>) -> Self {
        self.app = self.app.with_gate(gate.clone());
        self.poster = self.poster.with_gate(gate);
        self
    }

    pub fn pull_end_of_head(&self, repo: &Repo, number: u64) -> Result<(End, String), HostError> {
        pulls::end_of_head(&self.api(repo)?, number)
    }

    fn api<'a>(&'a self, repo: &'a Repo) -> Result<Api<'a>, HostError> {
        self.api_of(&self.app, repo)
    }

    fn api_of<'a>(&'a self, app: &'a AppClient, repo: &'a Repo) -> Result<Api<'a>, HostError> {
        let jwt = || self.jwt.jwt(repo).map_err(NoToken::Host);
        let token = app
            .token::<NoToken>(repo, KEEP_FOR, jwt, || Ok(()))
            .map_err(|error| match (error, self.lacks) {
                (NoToken::GitHub(Error::Status(422)), Some(lacks)) => {
                    HostError::NotSetUp(lacks.into())
                }
                (NoToken::GitHub(error), _) => error.into(),
                (NoToken::Host(error), _) => error,
            })?;
        Ok(Api { app, token, repo })
    }
}

impl GithubHost {
    fn poster_api<'a>(&'a self, repo: &'a Repo) -> Result<Api<'a>, HostError> {
        self.api_of(&self.poster, repo)
    }
}

impl ReadTokens for GithubHost {
    fn token(&self, repo: &Repo) -> Option<Result<Zeroizing<String>, Error>> {
        if !self.reads_only {
            return Some(Err(Error::Refused("only a reading client lends its token")));
        }
        Some(
            self.poster_api(repo)
                .map(|api| api.token.reveal())
                .map_err(|_| Error::Unavailable("the App's token was not released")),
        )
    }
}

impl Gates for GithubHost {
    fn open(&self, repo: &Repo, config: &Config) -> Result<Open, HostError> {
        post::open(&self.poster_api(repo)?, config)
    }

    fn standing(
        &self,
        repo: &Repo,
        config: &Config,
        main: &str,
        pulls: &[GatePull],
    ) -> Result<Standings, HostError> {
        Ok(post::standing(&self.poster_api(repo)?, config, main, pulls))
    }

    fn changes(&self, repo: &Repo, number: u64, head: &str) -> Result<Changes, HostError> {
        post::changes(&self.poster_api(repo)?, number, Some(head))
    }

    fn post(&self, repo: &Repo, post: &GatePost) -> Result<(), HostError> {
        if self.reads_only {
            return Err(HostError::Refused(READS_ONLY.into()));
        }
        post::post(&self.poster_api(repo)?, post)
    }
}

pub(super) fn sha_ok(sha: &str) -> Result<(), HostError> {
    let ok = matches!(sha.len(), 40 | 64)
        && sha
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if ok {
        Ok(())
    } else {
        Err(HostError::Refused(
            "a commit id is not 40 or 64 lowercase hex digits".into(),
        ))
    }
}

pub(super) fn branch_checked(branch: &str) -> Result<(), HostError> {
    if crate::delivery::config::branch_ok(branch) {
        Ok(())
    } else {
        Err(HostError::Refused(
            "the branch name is not a valid branch name".into(),
        ))
    }
}

impl Host for GithubHost {
    fn main_tip(&self, repo: &Repo, branch: &str) -> Result<String, HostError> {
        refs::tip(&self.api(repo)?, branch)
    }

    fn ready(&self, repo: &Repo, config: &Config) -> Result<Vec<ReadyPull>, HostError> {
        pulls::ready(&self.api(repo)?, config)
    }

    fn pull_end(&self, repo: &Repo, number: u64) -> Result<End, HostError> {
        pulls::end(&self.api(repo)?, number)
    }

    fn approved_by_person(&self, repo: &Repo, config: &Config, member: &Member) -> Option<bool> {
        pulls::by_person(&self.api(repo).ok()?, config, member).ok()
    }

    fn changed_lines(&self, repo: &Repo, number: u64) -> Option<u64> {
        let changes = post::changes(&self.poster_api(repo).ok()?, number, None).ok()?;
        Some(changes.files.iter().map(|f| f.lines).sum())
    }

    fn on_main(&self, repo: &Repo, branch: &str, sha: &str) -> Result<bool, HostError> {
        revert::on_main(&self.api(repo)?, branch, sha)
    }

    fn revert_commit(&self, repo: &Repo, sha: &str, base: &str) -> Result<String, HostError> {
        revert::commit(&self.api(repo)?, sha, base)
    }

    fn revert_branch(
        &self,
        repo: &Repo,
        name: &str,
        sha: &str,
        start: &str,
        undo: &str,
    ) -> Result<Branched, HostError> {
        revert::branch(&self.api(repo)?, name, sha, start, undo)
    }

    fn revert_pull(&self, repo: &Repo, ask: &RevertPullAsk<'_>) -> Result<RevertPull, HostError> {
        revert::pull(&self.api(repo)?, ask)
    }

    fn build(
        &self,
        repo: &Repo,
        branch: &str,
        n: u64,
        base: &str,
        members: &[Member],
    ) -> Result<Built, HostError> {
        refs::build(&self.api(repo)?, branch, n, base, members)
    }

    fn recheck(
        &self,
        repo: &Repo,
        config: &Config,
        members: &[Member],
    ) -> Result<Vec<Standing>, HostError> {
        pulls::recheck(&self.api(repo)?, config, members)
    }

    fn checks(&self, repo: &Repo, sha: &str) -> Result<Vec<CheckRun>, HostError> {
        Ok(runs::seen(&self.api(repo)?, sha)?.runs)
    }

    fn rerun(&self, repo: &Repo, sha: &str, names: &[String]) -> Result<Reran, HostError> {
        runs::rerun(&self.api(repo)?, sha, names)
    }

    fn look(&self, repo: &Repo, sha: &str, mark: u64, names: &[String]) -> Result<Look, HostError> {
        runs::look(&self.api(repo)?, sha, mark, names)
    }

    fn rerun_since(
        &self,
        repo: &Repo,
        sha: &str,
        mark: u64,
        names: &[String],
    ) -> Result<Reran, HostError> {
        runs::rerun_since(&self.api(repo)?, sha, mark, names)
    }

    fn diagnose(&self, repo: &Repo, sha: &str, names: &[String]) -> Result<Vec<Flaky>, HostError> {
        runs::diagnose(&self.api(repo)?, sha, names)
    }

    fn fast_forward(
        &self,
        repo: &Repo,
        branch: &str,
        expect: &str,
        tested: &str,
    ) -> Result<Moved, HostError> {
        refs::fast_forward(&self.api(repo)?, branch, expect, tested)
    }

    fn eject(&self, repo: &Repo, eject: &Eject) -> Result<(), HostError> {
        notify::eject(&self.api(repo)?, eject)
    }

    fn quarantine(
        &self,
        repo: &Repo,
        config: &Config,
        flaky: &[Flaky],
        now: u64,
    ) -> Result<u64, HostError> {
        quarantine::open(&self.api(repo)?, config, flaky, now)
    }
}
