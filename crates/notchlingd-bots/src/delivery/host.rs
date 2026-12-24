use crate::delivery_facts::{gate_facts, repro_of, Runs, Stores};
use crate::vault_ops::{reason_of, was_denied, ReleaseFor, VaultOps, WOULD_ASK};
use notchling_local_api::ApiError;
use notchling_work::delivery::config::{self, State};
use notchling_work::delivery::evidence::{self, Facts};
use notchling_work::delivery::shadow::End;
use notchling_work::delivery::source::Source;
use notchling_work::delivery::train::checks::CheckRun;
use notchling_work::delivery::train::gates::{
    Changes, GatePost, GatePull, Gates, Open, Reserved, Standings,
};
use notchling_work::delivery::train::github::{GithubHost, Jwt};
use notchling_work::delivery::train::host::{
    Branched, Built, Host, HostError, Moved, Reran, RevertPull, RevertPullAsk,
};
use notchling_work::delivery::train::landed::Look;
use notchling_work::delivery::train::types::{Eject, Flaky, Member, ReadyPull, Standing};
use notchling_work::github::write::{AppClient, WriteTransport};
use notchling_work::github::Repo;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub const LOOK_AGAIN: Duration = Duration::from_secs(60);
const NODE: &str = "delivery-train";

pub trait Keys: Send + Sync {
    fn key(&self, repo: &Repo, entry: &str) -> Result<Zeroizing<String>, HostError>;
}

pub struct VaultKeys {
    vault: Arc<VaultOps>,
    quiet: bool,
}

impl VaultKeys {
    pub fn new(vault: Arc<VaultOps>) -> VaultKeys {
        VaultKeys {
            vault,
            quiet: false,
        }
    }

    pub fn quiet(vault: Arc<VaultOps>) -> VaultKeys {
        VaultKeys { vault, quiet: true }
    }
}

pub const WOULD_ASK_TOLD: &str =
    "the delivery App's key would ask the user first, so nothing is read";

fn denied(error: &ApiError) -> HostError {
    if reason_of(error) == Some(WOULD_ASK) {
        return HostError::Refused(WOULD_ASK_TOLD.into());
    }
    if was_denied(error) {
        return HostError::Refused("the user did not release the delivery App's key".into());
    }
    if error.message.starts_with("No secret") {
        return HostError::NotSetUp(
            "the delivery App's key is not in the Secret Vault: save it under the name in deliveryAppKey"
                .into(),
        );
    }
    match error
        .data
        .as_ref()
        .and_then(|d| d.get("reason"))
        .and_then(Value::as_str)
    {
        Some("switch_off") => HostError::Refused("the Secret Vault is off".into()),
        Some("expired" | "cancelled" | "no_app") => {
            HostError::Refused("the delivery App's key was not released".into())
        }
        _ => HostError::Unavailable("the delivery App's key could not be read".into()),
    }
}

impl Keys for VaultKeys {
    fn key(&self, repo: &Repo, entry: &str) -> Result<Zeroizing<String>, HostError> {
        let who = ReleaseFor {
            node_name: NODE.to_string(),
            job: "train".to_string(),
            command: "train step".to_string(),
            folder: repo.full(),
            live: false,
            quiet: self.quiet,
        };
        self.vault
            .release_key(&who, entry, &|| Ok(()))
            .map_err(|e| denied(&e))
    }
}

pub(crate) struct VaultJwt {
    pub(crate) keys: Arc<dyn Keys>,
    pub(crate) app: String,
    pub(crate) entry: String,
}

impl Jwt for VaultJwt {
    fn jwt(&self, repo: &Repo) -> Result<Zeroizing<String>, HostError> {
        let key = self.keys.key(repo, &self.entry)?;
        AppClient::jwt(&self.app, &key)
            .map_err(|_| HostError::Refused("the delivery App's key is not a valid key".into()))
    }
}

struct Entry {
    looked: Instant,
    named: Option<(String, String)>,
    host: Option<Arc<GithubHost>>,
}

pub struct ConfiguredHost {
    source: Arc<dyn Source>,
    keys: Arc<dyn Keys>,
    transport: Arc<dyn WriteTransport>,
    entries: Mutex<BTreeMap<Repo, Entry>>,
    again: Duration,
    stores: Option<Arc<dyn Stores>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn not_named(why: &str) -> HostError {
    HostError::NotSetUp(format!(
        "the train has no GitHub side here: {why}. Put deliveryAppId and deliveryAppKey in {}",
        config::FILE
    ))
}

impl ConfiguredHost {
    pub fn new(
        source: Arc<dyn Source>,
        keys: Arc<dyn Keys>,
        transport: Arc<dyn WriteTransport>,
    ) -> ConfiguredHost {
        ConfiguredHost {
            source,
            keys,
            transport,
            entries: Mutex::new(BTreeMap::new()),
            again: LOOK_AGAIN,
            stores: None,
        }
    }

    pub fn with_stores(mut self, stores: Arc<dyn Stores>) -> ConfiguredHost {
        self.stores = Some(stores);
        self
    }

    fn config_of(&self, repo: &Repo) -> Option<config::Config> {
        let branch = self.source.default_branch(repo).ok()?;
        let text = self.source.config_text(repo, &branch).ok()?;
        let loaded = config::load(text.as_deref());
        (loaded.state == State::Valid).then_some(loaded.config)
    }

    pub fn looking_again_every(mut self, again: Duration) -> ConfiguredHost {
        self.again = again;
        self
    }

    fn named(&self, repo: &Repo) -> Result<Option<(String, String)>, HostError> {
        let branch = self.source.default_branch(repo).map_err(|e| {
            HostError::Unavailable(format!("the default branch can't be read: {e}"))
        })?;
        let text = self
            .source
            .config_text(repo, &branch)
            .map_err(|e| HostError::Unavailable(format!("{} can't be read: {e}", config::FILE)))?;
        let loaded = config::load(text.as_deref());
        if loaded.state != State::Valid {
            return Ok(None);
        }
        Ok(loaded
            .config
            .delivery_app_id
            .zip(loaded.config.delivery_app_key))
    }

    fn pick(&self, repo: &Repo) -> Result<Arc<GithubHost>, HostError> {
        let fresh = lock(&self.entries)
            .get(repo)
            .filter(|entry| entry.looked.elapsed() < self.again)
            .map(|entry| entry.host.clone());
        let host = match fresh {
            Some(host) => host,
            None => self.look(repo)?,
        };
        host.ok_or_else(|| not_named("the project's delivery.json names no delivery App"))
    }

    fn look(&self, repo: &Repo) -> Result<Option<Arc<GithubHost>>, HostError> {
        let named = self.named(repo)?;
        let mut entries = lock(&self.entries);
        let kept = entries
            .get(repo)
            .filter(|entry| entry.named == named)
            .and_then(|entry| entry.host.clone());
        let host = match (&named, kept) {
            (_, Some(kept)) => Some(kept),
            (Some((app, entry)), None) => Some(Arc::new(
                GithubHost::new(
                    self.transport.clone(),
                    Arc::new(VaultJwt {
                        keys: self.keys.clone(),
                        app: app.clone(),
                        entry: entry.clone(),
                    }),
                )
                .with_gate(crate::delivery_train::permission_ops::forge_gate()),
            )),
            (None, None) => None,
        };
        entries.insert(
            repo.clone(),
            Entry {
                looked: Instant::now(),
                named,
                host: host.clone(),
            },
        );
        Ok(host)
    }
}

impl Host for ConfiguredHost {
    fn main_tip(&self, repo: &Repo, branch: &str) -> Result<String, HostError> {
        self.pick(repo)?.main_tip(repo, branch)
    }

    fn ready(&self, repo: &Repo, config: &config::Config) -> Result<Vec<ReadyPull>, HostError> {
        self.pick(repo)?.ready(repo, config)
    }

    fn pull_end(&self, repo: &Repo, number: u64) -> Result<End, HostError> {
        self.pick(repo)?.pull_end(repo, number)
    }

    fn check_by_app(&self, repo: &Repo, sha: &str, name: &str, app: u64) -> Option<bool> {
        Host::check_by_app(self.pick(repo).ok()?.as_ref(), repo, sha, name, app)
    }

    fn approved_by_person(
        &self,
        repo: &Repo,
        config: &config::Config,
        member: &Member,
    ) -> Option<bool> {
        Host::approved_by_person(self.pick(repo).ok()?.as_ref(), repo, config, member)
    }

    fn changed_lines(&self, repo: &Repo, number: u64) -> Option<u64> {
        Host::changed_lines(self.pick(repo).ok()?.as_ref(), repo, number)
    }

    fn on_main(&self, repo: &Repo, branch: &str, sha: &str) -> Result<bool, HostError> {
        self.pick(repo)?.on_main(repo, branch, sha)
    }

    fn revert_commit(&self, repo: &Repo, sha: &str, base: &str) -> Result<String, HostError> {
        self.pick(repo)?.revert_commit(repo, sha, base)
    }

    fn revert_branch(
        &self,
        repo: &Repo,
        name: &str,
        sha: &str,
        start: &str,
        undo: &str,
    ) -> Result<Branched, HostError> {
        self.pick(repo)?.revert_branch(repo, name, sha, start, undo)
    }

    fn revert_pull(&self, repo: &Repo, ask: &RevertPullAsk<'_>) -> Result<RevertPull, HostError> {
        self.pick(repo)?.revert_pull(repo, ask)
    }

    fn build(
        &self,
        repo: &Repo,
        branch: &str,
        n: u64,
        base: &str,
        members: &[Member],
    ) -> Result<Built, HostError> {
        self.pick(repo)?.build(repo, branch, n, base, members)
    }

    fn recheck(
        &self,
        repo: &Repo,
        config: &config::Config,
        members: &[Member],
    ) -> Result<Vec<Standing>, HostError> {
        self.pick(repo)?.recheck(repo, config, members)
    }

    fn checks(&self, repo: &Repo, sha: &str) -> Result<Vec<CheckRun>, HostError> {
        self.pick(repo)?.checks(repo, sha)
    }

    fn rerun(&self, repo: &Repo, sha: &str, names: &[String]) -> Result<Reran, HostError> {
        self.pick(repo)?.rerun(repo, sha, names)
    }

    fn look(&self, repo: &Repo, sha: &str, mark: u64, names: &[String]) -> Result<Look, HostError> {
        self.pick(repo)?.look(repo, sha, mark, names)
    }

    fn rerun_since(
        &self,
        repo: &Repo,
        sha: &str,
        mark: u64,
        names: &[String],
    ) -> Result<Reran, HostError> {
        self.pick(repo)?.rerun_since(repo, sha, mark, names)
    }

    fn diagnose(&self, repo: &Repo, sha: &str, names: &[String]) -> Result<Vec<Flaky>, HostError> {
        self.pick(repo)?.diagnose(repo, sha, names)
    }

    fn fast_forward(
        &self,
        repo: &Repo,
        branch: &str,
        expect: &str,
        tested: &str,
    ) -> Result<Moved, HostError> {
        self.pick(repo)?.fast_forward(repo, branch, expect, tested)
    }

    fn eject(&self, repo: &Repo, eject: &Eject) -> Result<(), HostError> {
        self.pick(repo)?.eject(repo, eject)
    }

    fn quarantine(
        &self,
        repo: &Repo,
        config: &config::Config,
        flaky: &[Flaky],
        now: u64,
    ) -> Result<u64, HostError> {
        self.pick(repo)?.quarantine(repo, config, flaky, now)
    }
}

impl Gates for ConfiguredHost {
    fn open(&self, repo: &Repo, config: &config::Config) -> Result<Open, HostError> {
        self.pick(repo)?.open(repo, config)
    }

    fn standing(
        &self,
        repo: &Repo,
        config: &config::Config,
        main: &str,
        pulls: &[GatePull],
    ) -> Result<Standings, HostError> {
        self.pick(repo)?.standing(repo, config, main, pulls)
    }

    fn changes(&self, repo: &Repo, number: u64) -> Result<Changes, HostError> {
        self.pick(repo)?.changes(repo, number)
    }

    fn facts(
        &self,
        repo: &Repo,
        pull: &GatePull,
        main: &str,
        changes: &Changes,
        reserved: Reserved,
    ) -> Facts {
        let paths: Vec<&str> = changes.files.iter().map(|f| f.path.as_str()).collect();
        let (Some(stores), Some(config)) = (&self.stores, self.config_of(repo)) else {
            return evidence::wired(&paths);
        };
        let host = self.pick(repo);
        let runs = host
            .as_ref()
            .ok()
            .and_then(|host| host.checks(repo, &pull.head).ok())
            .unwrap_or_default();
        let repro = host
            .as_ref()
            .is_ok_and(|host| repro_of(host.as_ref(), repo, &config, &pull.head));
        gate_facts(
            stores.as_ref(),
            &config,
            repo,
            pull,
            main,
            changes,
            &Runs {
                checks: &runs,
                repro,
                reserved,
            },
        )
    }

    fn post(&self, repo: &Repo, post: &GatePost) -> Result<(), HostError> {
        self.pick(repo)?.post(repo, post)
    }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
