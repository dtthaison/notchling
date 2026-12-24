use crate::bots_loop::Sweep;
use crate::delivery_facts::{gate_facts, repro_of, Runs, Stores};
use crate::delivery_host::{Keys, VaultJwt, VaultKeys};
use crate::delivery_train::{Train, EVERY_MS};
use crate::switches::SwitchFlag;
use crate::vault_ops::VaultOps;
use notchling_work::delivery::config::{self, Config, State as ConfigState};
use notchling_work::delivery::evidence::Facts;
use notchling_work::delivery::shadow::{self, End};
use notchling_work::delivery::tier::Rules;
use notchling_work::delivery::train::gates::{
    Changes, GatePost, GatePull, Gates, Open, Reserved, Standings, Under,
};
use notchling_work::delivery::train::github::{GithubHost, Jwt, READS_OF_RESULTS};
use notchling_work::delivery::train::host::{Host, HostError};
use notchling_work::github::write::WriteTransport;
use notchling_work::github::{installs, Repo};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

pub const EVERY_SECS: u64 = 600;
pub const MAX_PULLS: usize = 40;
pub const MAX_SECS: u64 = 90;
const SHOWN_ERRORS: usize = 3;
const ERROR_CHARS: usize = 600;

pub const NEEDS_CHECKS: &str = "the App needs the Checks and Commit statuses permissions (read)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShadowApp {
    pub id: String,
    pub key: String,
    pub results: Vec<&'static str>,
}

pub type ShadowApps = Arc<dyn Fn(&str) -> Option<ShadowApp> + Send + Sync>;
pub type Signers = Arc<dyn Fn(&ShadowApp) -> Arc<dyn Jwt> + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastPass {
    pub at: u64,
    pub complete: bool,
    pub error: Option<String>,
}

pub fn results_granted(rows: &[installs::Row], owner: &str) -> Vec<&'static str> {
    let ours: Vec<&installs::Row> = rows
        .iter()
        .filter(|row| !row.suspended && row.account.eq_ignore_ascii_case(owner))
        .collect();
    READS_OF_RESULTS
        .into_iter()
        .filter(|name| {
            ours.iter()
                .any(|row| matches!(row.permissions[*name].as_str(), Some("read" | "write")))
        })
        .collect()
}

pub fn vault_signers(vault: Arc<VaultOps>) -> Signers {
    let keys: Arc<dyn Keys> = Arc::new(VaultKeys::quiet(vault));
    Arc::new(move |app| {
        Arc::new(VaultJwt {
            keys: keys.clone(),
            app: app.id.clone(),
            entry: app.key.clone(),
        }) as Arc<dyn Jwt>
    })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct Reading<'a> {
    host: &'a GithubHost,
    stores: &'a dyn Stores,
    config: &'a Config,
    unread: Mutex<Option<String>>,
}

impl Gates for Reading<'_> {
    fn open(&self, repo: &Repo, config: &Config) -> Result<Open, HostError> {
        self.host.open(repo, config)
    }

    fn standing(
        &self,
        repo: &Repo,
        config: &Config,
        main: &str,
        pulls: &[GatePull],
    ) -> Result<Standings, HostError> {
        self.host.standing(repo, config, main, pulls)
    }

    fn changes(&self, repo: &Repo, number: u64) -> Result<Changes, HostError> {
        self.host.changes(repo, number)
    }

    fn facts(
        &self,
        repo: &Repo,
        pull: &GatePull,
        main: &str,
        changes: &Changes,
        reserved: Reserved,
    ) -> Facts {
        let checks = match Host::checks(self.host, repo, &pull.head) {
            Ok(runs) => runs,
            Err(error) => {
                let why = match error {
                    HostError::Refused(_) => NEEDS_CHECKS.to_string(),
                    other => other.to_string(),
                };
                *lock(&self.unread) = Some(format!("the check runs can't be read: {why}"));
                Vec::new()
            }
        };
        let repro = repro_of(self.host, repo, self.config, &pull.head);
        gate_facts(
            self.stores,
            self.config,
            repo,
            pull,
            main,
            changes,
            &Runs {
                checks: &checks,
                repro,
                reserved,
            },
        )
    }

    fn post(&self, repo: &Repo, post: &GatePost) -> Result<(), HostError> {
        self.host.post(repo, post)
    }
}

struct Project<'a> {
    repo: &'a Repo,
    config: Config,
    text: Option<String>,
}

pub struct ShadowSweep {
    train: Arc<Train>,
    apps: ShadowApps,
    signers: Signers,
    transport: Arc<dyn WriteTransport>,
    stores: Arc<dyn Stores>,
    switches: [Arc<SwitchFlag>; 2],
    hosts: Mutex<BTreeMap<String, (ShadowApp, Arc<GithubHost>)>>,
    turns: Mutex<BTreeMap<String, Arc<Mutex<u64>>>>,
}

impl ShadowSweep {
    pub fn new(
        train: Arc<Train>,
        apps: ShadowApps,
        signers: Signers,
        transport: Arc<dyn WriteTransport>,
        stores: Arc<dyn Stores>,
        switches: [Arc<SwitchFlag>; 2],
    ) -> ShadowSweep {
        ShadowSweep {
            train,
            apps,
            signers,
            transport,
            stores,
            switches,
            hosts: Mutex::new(BTreeMap::new()),
            turns: Mutex::new(BTreeMap::new()),
        }
    }

    fn may_read(&self) -> bool {
        self.switches.iter().all(|switch| switch.is_on())
    }

    pub fn pass(&self, repo: &Repo) {
        if !self.may_read() {
            return;
        }
        let project = repo.full();
        let turn = lock(&self.turns)
            .entry(shadow::key(&project))
            .or_default()
            .clone();
        let mut looked = lock(&turn);
        let at = self.train.now();
        if *looked != 0 && at.saturating_sub(*looked) < EVERY_SECS {
            return;
        }
        *looked = at;
        let error = match self.project(repo) {
            Ok(None) => return,
            Ok(Some(found)) => match self.read(&found, at) {
                Ok(errors) if errors.is_empty() => {
                    shadow::passed(self.train.data_dir(), &project, at).err()
                }
                Ok(errors) => Some(told(&errors)),
                Err(error) => Some(error),
            },
            Err(error) => Some(error),
        };
        self.train.keep_shadow_pass(
            &project,
            LastPass {
                at,
                complete: error.is_none(),
                error: error.map(|e| e.chars().take(ERROR_CHARS).collect()),
            },
        );
    }

    fn project<'a>(&self, repo: &'a Repo) -> Result<Option<Project<'a>>, String> {
        let source = self.train.source();
        let branch = source
            .default_branch(repo)
            .map_err(|e| format!("the default branch can't be read: {e}"))?;
        let text = source
            .config_text(repo, &branch)
            .map_err(|e| format!("{} can't be read: {e}", config::FILE))?;
        let loaded = config::load(text.as_deref());
        match loaded.state {
            ConfigState::Valid => Ok(Some(Project {
                repo,
                config: loaded.config,
                text,
            })),
            ConfigState::Missing => Ok(None),
            ConfigState::Broken => Err(format!("{} is broken", config::FILE)),
        }
    }

    fn app(&self, project: &Project) -> Option<ShadowApp> {
        self.train
            .projects()
            .into_iter()
            .filter(|(_, text)| Repo::parse(text).is_ok_and(|r| r == *project.repo))
            .find_map(|(name, _)| (self.apps)(&name))
            .or_else(|| {
                let config = &project.config;
                config
                    .delivery_app_id
                    .clone()
                    .zip(config.delivery_app_key.clone())
                    .map(|(id, key)| ShadowApp {
                        id,
                        key,
                        results: Vec::new(),
                    })
            })
    }

    fn host(&self, project: &Project) -> Result<Arc<GithubHost>, String> {
        let app = self.app(project).ok_or_else(|| {
            format!(
                "there is no GitHub App: set up your organization's App, or put deliveryAppId and deliveryAppKey in {}",
                config::FILE
            )
        })?;
        let key = shadow::key(&project.repo.full());
        let mut hosts = lock(&self.hosts);
        if let Some((_, host)) = hosts.get(&key).filter(|(held, _)| *held == app) {
            return Ok(host.clone());
        }
        let host = Arc::new(GithubHost::reading(
            self.transport.clone(),
            (self.signers)(&app),
            &app.results,
        ));
        hosts.insert(key, (app, host.clone()));
        Ok(host)
    }

    fn read(&self, project: &Project, at: u64) -> Result<Vec<String>, String> {
        let (repo, config) = (project.repo, &project.config);
        let name = repo.full();
        let data_dir = self.train.data_dir();
        let host = self.host(project)?;
        let reading = Reading {
            host: &host,
            stores: self.stores.as_ref(),
            config,
            unread: Mutex::new(None),
        };
        let open = reading.open(repo, config).map_err(|e| e.to_string())?;
        let rules = Rules::from_text(project.text.as_deref());
        let under = Under {
            gates: &reading,
            repo,
            config,
            rules: &rules,
            main: &open.main,
        };
        let late = || self.train.now().saturating_sub(at) >= MAX_SECS;
        let too_long = format!("the pass took more than {MAX_SECS} seconds");
        let mut errors = Vec::new();
        let ready: Vec<&GatePull> = open.pulls.iter().filter(|p| !p.draft).collect();
        if ready.len() > MAX_PULLS {
            errors.push(format!(
                "more than {MAX_PULLS} pull requests are open: only the first {MAX_PULLS} were judged"
            ));
        }
        for pull in ready.into_iter().take(MAX_PULLS) {
            if late() {
                errors.push(too_long);
                return Ok(errors);
            }
            let judged = shadow::judge_pull(&under, pull);
            let unread = lock(&reading.unread).take();
            match (judged, unread) {
                (Err(error), _) => errors.push(format!("#{}: {error}", pull.number)),
                (Ok(_), Some(why)) => errors.push(format!("#{}: {why}", pull.number)),
                (Ok(judgement), None) => {
                    shadow::observe(data_dir, &name, pull.number, &pull.head, &judgement, at)?
                }
            }
        }
        let listed: BTreeSet<u64> = open.pulls.iter().map(|p| p.number).collect();
        for number in shadow::open_pulls(data_dir, &name)? {
            if listed.contains(&number) {
                continue;
            }
            if late() {
                errors.push(too_long);
                return Ok(errors);
            }
            match Host::pull_end(host.as_ref(), repo, number) {
                Ok(End::Open) => {}
                Ok(end) => shadow::settle(data_dir, &name, number, end, at)?,
                Err(error) => errors.push(format!("#{number}: {error}")),
            }
        }
        Ok(errors)
    }
}

fn told(errors: &[String]) -> String {
    let mut shown: Vec<String> = errors.iter().take(SHOWN_ERRORS).cloned().collect();
    if errors.len() > SHOWN_ERRORS {
        shown.push(format!("{} more", errors.len() - SHOWN_ERRORS));
    }
    shown.join("; ")
}

impl Sweep for ShadowSweep {
    fn sweep(&self, _now_ms: i64) {
        for repo in self.train.repos() {
            self.pass(&repo);
        }
    }

    fn every_ms(&self) -> i64 {
        EVERY_MS
    }
}

#[cfg(test)]
#[path = "shadow_sweep_tests.rs"]
mod tests;
