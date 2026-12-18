use crate::bots_publish::Keys;
use crate::delivery_ops::{DeliveryOps, Planned};
use crate::op_group::OpGroup;
use crate::switches::SwitchFlag;
use notchling_engine::bots::publish::Failure as KeyFailure;
use notchling_engine::delivery::edit::Edit;
use notchling_engine::delivery::pull::{self, Failure, Opened, Rest, Target};
use notchling_engine::delivery::pull_tree::{self, TreePull};
use notchling_engine::github::write::{AppClient, Token};
use notchling_engine::github::{Error, Repo};
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec};
use serde_json::{json, Value};
use std::cell::Cell;
use std::sync::Arc;
use std::time::Duration;

const ITEM: &str = "delivery-config";
const TOKEN_LIFE: Duration = Duration::ZERO;

pub struct FilePull {
    pub path: String,
    pub prefix: &'static str,
    pub title: String,
    pub body: String,
    pub content: String,
}

pub trait Proposer: Send + Sync {
    fn open(&self, project: Option<&str>, repo: &Repo, edit: &Edit) -> Result<Opened, Failure>;

    fn open_file(&self, _: Option<&str>, _: &Repo, _: &FilePull) -> Result<Opened, Failure> {
        Err(Failure::Github("not_set_up"))
    }

    fn open_tree(&self, _: Option<&str>, _: &Repo, _: &TreePull) -> Result<Opened, Failure> {
        Err(Failure::Github("not_set_up"))
    }
}

pub struct NotSetUp;

impl Proposer for NotSetUp {
    fn open(&self, _: Option<&str>, _: &Repo, _: &Edit) -> Result<Opened, Failure> {
        Err(Failure::Github("not_set_up"))
    }
}

pub struct BotProposer {
    app: AppClient,
    keys: Arc<dyn Keys>,
    switches: [Arc<SwitchFlag>; 2],
}

impl BotProposer {
    pub fn new(app: AppClient, keys: Arc<dyn Keys>, switches: [Arc<SwitchFlag>; 2]) -> Self {
        BotProposer {
            app,
            keys,
            switches,
        }
    }

    fn gate(&self) -> Result<(), KeyFailure> {
        let [bots, vault] = &self.switches;
        if !bots.is_on() {
            return Err(KeyFailure::Refused("switch_off"));
        }
        if !vault.is_on() {
            return Err(KeyFailure::Refused("vault_off"));
        }
        Ok(())
    }
}

struct Call<'a> {
    app: &'a AppClient,
    token: Arc<Token>,
    gate: &'a dyn Fn() -> Result<(), KeyFailure>,
    stopped: Cell<Option<&'static str>>,
}

impl Rest for Call<'_> {
    fn request(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, Error> {
        if let Err(failure) = (self.gate)() {
            self.stopped.set(Some(failure.reason()));
            return Err(Error::Forbidden);
        }
        self.app.request(&self.token, method, path, body)
    }
}

impl BotProposer {
    fn with_call(
        &self,
        project: Option<&str>,
        repo: &Repo,
        upgrade: Option<&TreePull>,
        work: impl FnOnce(&dyn Rest) -> Result<Opened, Failure>,
    ) -> Result<Opened, Failure> {
        let project = project.ok_or(Failure::Github("no_bot_project"))?;
        let mut parts = Vec::new();
        let (item, action) = if let Some(tree) = upgrade {
            pull_tree::check(tree)?;
            self.gate()
                .map_err(|failure| Failure::Github(failure.reason()))?;
            parts.extend([
                tree.title.as_bytes(),
                tree.body.as_bytes(),
                tree.branch.as_bytes(),
            ]);
            for file in tree.files {
                parts.push(file.path.as_bytes());
                parts.extend(file.bytes.as_deref());
            }
            self.keys
                .check_upload(&parts)
                .map_err(|failure| Failure::Github(failure.reason()))?;
            (tree.branch, "upgrade")
        } else {
            (ITEM, "propose")
        };
        let token = self
            .app
            .token_for::<KeyFailure>(
                item,
                repo,
                TOKEN_LIFE,
                || self.keys.jwt(project, item, &repo.full(), action),
                || self.gate(),
            )
            .map_err(|failure| Failure::Github(failure.reason()))?;
        if parts
            .iter()
            .any(|part| token.appears_in(&String::from_utf8_lossy(part)))
        {
            return Err(Failure::Github("secret_in_change"));
        }
        let gate = || self.gate();
        let call = Call {
            app: &self.app,
            token,
            gate: &gate,
            stopped: Cell::new(None),
        };
        let result = work(&call);
        match call.stopped.get() {
            Some(reason) => Err(Failure::Github(reason)),
            None => result,
        }
    }
}

impl Proposer for BotProposer {
    fn open(&self, project: Option<&str>, repo: &Repo, edit: &Edit) -> Result<Opened, Failure> {
        self.with_call(project, repo, None, |rest| {
            pull::open(rest, repo, &edit.content, &edit.changes)
        })
    }

    fn open_file(
        &self,
        project: Option<&str>,
        repo: &Repo,
        file: &FilePull,
    ) -> Result<Opened, Failure> {
        let body = |_: bool| file.body.clone();
        let target = Target {
            path: &file.path,
            prefix: file.prefix,
            title: &file.title,
            adopt_title: &file.title,
            body: &body,
        };
        self.with_call(project, repo, None, |rest| {
            pull::open_to(rest, repo, &target, &file.content)
        })
    }

    fn open_tree(
        &self,
        project: Option<&str>,
        repo: &Repo,
        tree: &TreePull,
    ) -> Result<Opened, Failure> {
        self.with_call(project, repo, Some(tree), |rest| {
            pull_tree::open_tree(rest, repo, tree)
        })
    }
}

pub struct DeliveryPropose {
    ops: Arc<DeliveryOps>,
    proposer: Arc<dyn Proposer>,
}

impl DeliveryPropose {
    pub fn new(ops: Arc<DeliveryOps>, proposer: Arc<dyn Proposer>) -> Arc<DeliveryPropose> {
        Arc::new(DeliveryPropose { ops, proposer })
    }

    pub fn propose(&self, args: &Value) -> Result<Value, ApiError> {
        let plan = self.ops.planned(args)?;
        self.ops.phase_guard(&plan)?;
        let Planned {
            repo, state, edit, ..
        } = plan;
        let project = self.ops.project_name(&repo);
        let opened = self
            .proposer
            .open(project.as_deref(), &repo, &edit)
            .map_err(|failure| refused(&failure))?;
        Ok(json!({
            "project": repo.full(),
            "pull": {
                "number": opened.number,
                "url": opened.url,
                "branch": opened.branch,
                "base": opened.base,
            },
            "adopt": opened.adopt,
            "base": {"state": state},
            "changes": edit.changes,
            "unknown": edit.unknown,
        }))
    }
}

pub(crate) fn refused(failure: &Failure) -> ApiError {
    let reason = failure.reason();
    use notchling_locale::inbox as words;
    let message = match reason {
        "base_not_on_github" => words::upgrade_pull_base(),
        "secret_in_change" => words::upgrade_pull_secret(),
        "vault_unavailable" => words::upgrade_pull_vault(),
        "branch_taken" => words::upgrade_pull_taken(),
        "bad_publish_target" => words::upgrade_pull_target(),
        "too_large" => words::upgrade_pull_large(),
        "bad_path" => words::upgrade_pull_path(),
        "unchanged" => "The file on the default branch already says this.",
        "already_proposed" => "This change is already proposed on a branch of the project.",
        "not_set_up" => "Opening pull requests is not set up on this Mac yet.",
        "no_bot_project" => {
            "The project has no bot in Notchling, so there is no key to open the pull request with."
        }
        "switch_off" => "Turn the Bots switch on to open the pull request.",
        "vault_off" => "Turn the Vault switch on to release the bot's key.",
        "key_denied" | "key_not_released" => "The bot's key was not released.",
        "no_app_id" => "The project has no GitHub App id set for its bot.",
        "github_auth" => "GitHub did not accept the bot's key. Check the App id and the key.",
        "key_invalid" => "The bot's key is not a valid GitHub App key.",
        "key_unavailable" => "The bot's key could not be read from the Vault.",
        "github_forbidden" => words::upgrade_pull_forbidden(),
        "github_not_found" => "GitHub has no such repository, or the bot can't see it.",
        "github_rate" => "GitHub is limiting requests. Try again later.",
        _ => "GitHub did not take the pull request.",
    };
    let error = if reason == "unchanged" {
        ApiError::bad_request(message)
    } else {
        ApiError::new(ErrorCode::Failed, message)
    };
    error.with_reason(reason)
}

impl OpGroup for DeliveryPropose {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELIVERY_CONFIG_PROPOSE => Some(OpSpec::AGENT_ACTS),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_CONFIG_PROPOSE => self.propose(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "delivery_propose_tests.rs"]
mod delivery_propose_tests;
