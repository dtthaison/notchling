use crate::bots_build_outside::SECRET_IN_CHANGE;
use crate::bots_build_ports::{
    BuildFailure, BuildItem, Publish, PublishAction, PublishRequest, PublishResult, Still,
};
use crate::bots_publish_git::GitPush;
use crate::bots_publish_probe::ProbePort;
use crate::switches::SwitchFlag;
use crate::vault_ops::{was_denied, ReleaseFor, VaultOps};
use notchling_local_api::ApiError;
use notchling_work::bots::machine::{Detail, State};
use notchling_work::bots::publish::{Action, Failure, Head, Publisher};
use notchling_work::bots::publish_ledger::{Query, Scope};
use notchling_work::bots::publish_text::word;
use notchling_work::bots::BotStore;
use notchling_work::github::write::{AppClient, Token};
use notchling_work::github::Repo;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::Duration;
use zeroize::Zeroizing;

pub const KEY_NAME: &str = "github-notchling-agents-app-key";
const PUSH_TOKEN_LIFE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbePush {
    pub branch: String,
    pub base: String,
    pub sha: String,
}

pub trait Keys: Send + Sync {
    fn check_upload(&self, _parts: &[&[u8]]) -> Result<(), Failure> {
        Err(Failure::Refused("vault_unavailable"))
    }

    fn entry_in(&self, _parts: &[&[u8]]) -> Option<String> {
        None
    }

    fn jwt(
        &self,
        project: &str,
        item: &str,
        repo: &str,
        action: &str,
    ) -> Result<Zeroizing<String>, Failure>;
}

pub type AppIds = Arc<dyn Fn(&str) -> Option<crate::github_app_wiring::AppRef> + Send + Sync>;

pub struct VaultKeys {
    vault: Arc<VaultOps>,
    app_ids: AppIds,
    quiet: bool,
}

impl VaultKeys {
    pub fn new(vault: Arc<VaultOps>, app_ids: AppIds) -> VaultKeys {
        VaultKeys {
            vault,
            app_ids,
            quiet: false,
        }
    }

    pub fn quietly(mut self) -> VaultKeys {
        self.quiet = true;
        self
    }
}

fn key_failure(error: &ApiError) -> Failure {
    if was_denied(error) {
        return Failure::Refused("key_denied");
    }
    match error
        .data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
    {
        Some("switch_off") => Failure::Refused("vault_off"),
        Some("expired" | "cancelled" | "no_app" | "busy") => Failure::Refused("key_not_released"),
        _ => Failure::Failed("key_unavailable"),
    }
}

impl Keys for VaultKeys {
    fn check_upload(&self, parts: &[&[u8]]) -> Result<(), Failure> {
        match self.vault.store().secret_in(parts) {
            Ok(None) => Ok(()),
            Ok(Some(_)) => Err(Failure::Refused(SECRET_IN_CHANGE)),
            Err(_) => Err(Failure::Refused("vault_unavailable")),
        }
    }

    fn entry_in(&self, parts: &[&[u8]]) -> Option<String> {
        self.vault.store().secret_in(parts).ok().flatten()
    }

    fn jwt(
        &self,
        project: &str,
        item: &str,
        repo: &str,
        action: &str,
    ) -> Result<Zeroizing<String>, Failure> {
        let app = (self.app_ids)(project).ok_or(Failure::Refused("no_app_id"))?;
        let who = ReleaseFor {
            node_name: word("bots-publish-identity").to_string(),
            job: item.to_string(),
            command: format!("publish {action}"),
            folder: repo.to_string(),
            live: false,
            quiet: self.quiet,
        };
        let key = self
            .vault
            .release_key(&who, &app.key, &|| Ok(()))
            .map_err(|e| key_failure(&e))?;
        AppClient::jwt(&app.id, &key).map_err(|_| Failure::Refused("key_invalid"))
    }
}

pub struct RealPublish {
    store: Arc<BotStore>,
    app: AppClient,
    keys: Arc<dyn Keys>,
    switches: [Arc<SwitchFlag>; 2],
    root: PathBuf,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    busy: Mutex<()>,
    found: Mutex<HashMap<String, String>>,
    #[cfg(test)]
    remote: Option<String>,
}

fn slug(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

fn issue_of(branch: &str) -> u64 {
    branch
        .strip_prefix("agent/")
        .and_then(|rest| rest.split('-').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

impl RealPublish {
    pub fn new(
        store: Arc<BotStore>,
        app: AppClient,
        keys: Arc<dyn Keys>,
        switches: [Arc<SwitchFlag>; 2],
        root: PathBuf,
        now: Arc<dyn Fn() -> i64 + Send + Sync>,
    ) -> RealPublish {
        RealPublish {
            store,
            app,
            keys,
            switches,
            root,
            now,
            busy: Mutex::new(()),
            found: Mutex::default(),
            #[cfg(test)]
            remote: None,
        }
    }

    #[cfg(test)]
    pub fn with_remote(mut self, remote: String) -> RealPublish {
        self.remote = Some(remote);
        self
    }

    fn gate(&self, still: Still<'_>) -> Result<(), Failure> {
        let [bots, vault] = &self.switches;
        if !bots.is_on() {
            return Err(Failure::Refused("switch_off"));
        }
        if !vault.is_on() {
            return Err(Failure::Refused("vault_off"));
        }
        still().map_err(Failure::Refused)
    }

    fn check_upload(&self, item: &str, parts: &[&[u8]]) -> Result<(), Failure> {
        let checked = self.keys.check_upload(parts);
        if matches!(checked, Err(Failure::Refused(SECRET_IN_CHANGE))) {
            if let Some(entry) = self.keys.entry_in(parts) {
                let mut found = self.found.lock().unwrap_or_else(|e| e.into_inner());
                found.insert(item.to_string(), entry);
            }
        }
        checked
    }

    fn holds_secret(&self, item: &str, text: &str) -> Result<bool, Failure> {
        self.check_upload(item, &[text.as_bytes()]).map(|()| false)
    }

    fn pull_head(&self, request: &PublishRequest, pull: u64) -> Result<String, Failure> {
        let rows = self
            .store
            .publishes(Query {
                organization: Some(&request.item.organization),
                item: Some(&request.item.item),
                project: None,
                limit: 200,
                before: None,
            })
            .map_err(|_| Failure::Failed("publish_ledger"))?;
        let draft = rows
            .into_iter()
            .find(|r| r.action == "draft_pr" && r.state == "done" && r.number == Some(pull))
            .ok_or(Failure::Refused("no_draft_pr"))?;
        let item = &request.item;
        self.store
            .pushed(&item.organization, &item.item, &draft.target)
            .map_err(|_| Failure::Failed("publish_ledger"))?
            .landed
            .into_iter()
            .next()
            .or(draft.sha)
            .ok_or(Failure::Refused("no_draft_pr"))
    }

    fn token_for(
        &self,
        repo: &Repo,
        item: &BuildItem,
        repo_text: &str,
        push: bool,
        still: Still<'_>,
    ) -> Result<Arc<Token>, Failure> {
        let keep = if push {
            PUSH_TOKEN_LIFE
        } else {
            Duration::ZERO
        };
        let action = if push { "push" } else { "write" };
        self.app.token_for::<Failure>(
            &item.organization,
            repo,
            keep,
            || self.keys.jwt(&item.project, &item.item, repo_text, action),
            || self.gate(still),
        )
    }

    fn git(&self, repo: &Repo, clone: PathBuf) -> GitPush {
        GitPush {
            root: self.root.clone(),
            clone,
            repo: repo.clone(),
            #[cfg(test)]
            remote: self.remote.clone(),
        }
    }

    fn probe_push_run(
        &self,
        item: &BuildItem,
        repo_text: &str,
        issue: u64,
        ordinal: u32,
    ) -> Result<ProbePush, Failure> {
        let still: Still<'_> = &|| Ok(());
        self.gate(still)?;
        let repo = Repo::parse(repo_text).map_err(|_| Failure::Refused("bad_publish_target"))?;
        let git = self.git(&repo, PathBuf::new());
        let scratch = git.scratch("sha1")?;
        let branch = format!("agent/{issue}-probe");
        let done = self
            .store
            .publishes(Query {
                organization: Some(&item.organization),
                item: Some(&item.item),
                project: None,
                limit: 200,
                before: None,
            })
            .map_err(|_| Failure::Failed("publish_ledger"))?
            .into_iter()
            .find(|r| r.action == "push" && r.state == "done")
            .and_then(|r| r.sha);
        let state = slug(&State::Building.as_text());
        let step = slug(Detail::Writing.as_str());
        let scope = Scope {
            organization: &item.organization,
            project: &item.project,
            item: &item.item,
            state: &state,
            attempt: 1,
            step: &step,
            index: Some(ordinal),
            run: item.run.as_deref(),
        };
        let token = |push: bool| self.token_for(&repo, item, repo_text, push, still);
        let publisher = Publisher {
            store: &self.store,
            app: &self.app,
            repo: &repo,
            git: &scratch,
            token: &token,
            gate: &|| self.gate(still),
            holds_vault_value: &|text| self.holds_secret(&item.item, text),
            now: &|| (self.now)(),
        };
        let installation = token(true)?;
        let default = publisher.default_branch(&installation)?;
        self.gate(still)?;
        let base = scratch.fetch_base(&default, &installation)?;
        let sha = match done {
            Some(sha) => sha,
            None => scratch.probe_commit(&base, issue)?,
        };
        publisher.run(
            scope,
            Action::Push(Head {
                issue,
                branch: &branch,
                base: &base,
                sha: &sha,
                own: &[],
            }),
        )?;
        Ok(ProbePush { branch, base, sha })
    }

    fn run(&self, request: PublishRequest, still: Still<'_>) -> Result<PublishResult, Failure> {
        let repo =
            Repo::parse(&request.repo).map_err(|_| Failure::Refused("bad_publish_target"))?;
        let state = slug(&request.state.as_text());
        let step = slug(request.step.as_str());
        let scope = Scope {
            organization: &request.item.organization,
            project: &request.item.project,
            item: &request.item.item,
            state: &state,
            attempt: i64::from(request.attempt),
            step: &step,
            index: request.ordinal,
            run: request.item.run.as_deref(),
        };
        let git = self.git(
            &repo,
            match &request.action {
                PublishAction::Push { clone, .. } => clone.clone(),
                _ => PathBuf::new(),
            },
        );
        let token = |push: bool| self.token_for(&repo, &request.item, &request.repo, push, still);
        let publisher = Publisher {
            store: &self.store,
            app: &self.app,
            repo: &repo,
            git: &git,
            token: &token,
            gate: &|| self.gate(still),
            holds_vault_value: &|text| self.holds_secret(&request.item.item, text),
            now: &|| (self.now)(),
        };
        let action = match &request.action {
            PublishAction::Push { branch, sha, .. } => {
                return done(publisher.run_push(
                    scope,
                    issue_of(branch),
                    branch,
                    sha,
                    |base, token| {
                        let base = git.base_of(sha, base, token)?;
                        let parts = git.published(&base, sha)?;
                        let parts: Vec<&[u8]> = parts.iter().map(Vec::as_slice).collect();
                        self.check_upload(&request.item.item, &parts)?;
                        Ok(base)
                    },
                )?);
            }
            PublishAction::DraftPr {
                branch,
                title,
                proof,
            } => Action::Draft {
                branch,
                title,
                proof,
                summary: None,
            },
            PublishAction::Ready { number } => {
                let sha = self.pull_head(&request, *number)?;
                return done(publisher.run(
                    scope,
                    Action::Ready {
                        pull: *number,
                        sha: &sha,
                    },
                )?);
            }
            PublishAction::Issue { title, body } => Action::Issue { title, body },
            PublishAction::Child {
                parent,
                title,
                body,
            } => Action::Child {
                parent: *parent,
                title,
                body,
            },
            PublishAction::Label { number, label } => Action::Label {
                issue: *number,
                label,
                add: true,
            },
            PublishAction::Unlabel { number, label } => Action::Label {
                issue: *number,
                label,
                add: false,
            },
            PublishAction::Comment { number, body } => Action::Comment {
                issue: *number,
                body,
            },
        };
        done(publisher.run(scope, action)?)
    }
}

fn done(row: notchling_work::bots::publish_ledger::Row) -> Result<PublishResult, Failure> {
    Ok(PublishResult {
        sha: row.sha,
        number: row.number,
        url: row.url,
    })
}

impl ProbePort for RealPublish {
    fn probe_push(
        &self,
        item: &BuildItem,
        repo_text: &str,
        issue: u64,
        ordinal: u32,
    ) -> Result<ProbePush, BuildFailure> {
        let _one = one_at_a_time(&self.busy)?;
        self.probe_push_run(item, repo_text, issue, ordinal)
            .map_err(|failure| BuildFailure {
                reason: failure.reason(),
            })
    }
}

fn one_at_a_time(busy: &Mutex<()>) -> Result<MutexGuard<'_, ()>, BuildFailure> {
    match busy.try_lock() {
        Ok(one) => Ok(one),
        Err(TryLockError::Poisoned(broken)) => Ok(broken.into_inner()),
        Err(TryLockError::WouldBlock) => Err(BuildFailure {
            reason: "publisher_busy",
        }),
    }
}

impl Publish for RealPublish {
    fn publish(&self, request: PublishRequest) -> Result<PublishResult, BuildFailure> {
        self.publish_while(request, &|| Ok(()))
    }

    fn publish_while(
        &self,
        request: PublishRequest,
        still: Still<'_>,
    ) -> Result<PublishResult, BuildFailure> {
        let _one = one_at_a_time(&self.busy)?;
        self.run(request, still).map_err(|failure| BuildFailure {
            reason: failure.reason(),
        })
    }

    fn secret_found(&self, item: &str) -> Option<String> {
        let mut found = self.found.lock().unwrap_or_else(|e| e.into_inner());
        found.remove(item)
    }
}

#[cfg(test)]
#[path = "publish_tests.rs"]
mod tests;
