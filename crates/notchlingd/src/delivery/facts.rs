use notchling_engine::app_update::feed;
use notchling_engine::delegate::record::{self, Delegation};
use notchling_engine::delivery::config::Config;
use notchling_engine::delivery::evidence::{self, Facts};
use notchling_engine::delivery::revert;
use notchling_engine::delivery::sources::{self, review_of};
use notchling_engine::delivery::train::checks::{self, CheckRun, Checks};
use notchling_engine::delivery::train::gates::{Changes, GatePull};
use notchling_engine::delivery::train::github::verifier_app;
use notchling_engine::delivery::train::history::{self, Event};
use notchling_engine::delivery::train::host::Host;
use notchling_engine::github::{GitHub, Repo};
use notchling_engine::machines::release_download::ReleaseDownloads;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const VERIFIED_LABEL: &str = "notchling:verified";
pub const FEED_KEEP_SECS: u64 = 600;

pub trait Stores: Send + Sync {
    fn now(&self) -> u64;
    fn records(&self) -> Vec<Delegation>;
    fn events(&self, project: &str) -> Vec<Event>;
    fn reverts_armed(&self, project: &str, events: &[Event]) -> bool;
    fn beta_ahead(&self) -> Option<bool>;
    fn issues_verified(&self, repo: &Repo, pull: u64, trusted: &[String]) -> bool;
}

pub struct LiveStores {
    data_dir: PathBuf,
    github: Arc<dyn GitHub>,
    downloads: Arc<dyn ReleaseDownloads>,
    now: Arc<dyn Fn() -> u64 + Send + Sync>,
    feed: Mutex<Option<(u64, Option<bool>)>>,
}

impl LiveStores {
    pub fn new(
        data_dir: PathBuf,
        github: Arc<dyn GitHub>,
        downloads: Arc<dyn ReleaseDownloads>,
        now: Arc<dyn Fn() -> u64 + Send + Sync>,
    ) -> LiveStores {
        LiveStores {
            data_dir,
            github,
            downloads,
            now,
            feed: Mutex::new(None),
        }
    }

    fn read_feed(&self) -> Option<bool> {
        let scratch = self.data_dir.join("updates");
        std::fs::create_dir_all(&scratch).ok()?;
        let dest = scratch.join(".appcast-delivery.xml");
        let fetched = self
            .downloads
            .fetch(&feed::feed_url(), &dest, feed::MAX_FEED)
            .and_then(|()| std::fs::read_to_string(&dest).map_err(|e| e.to_string()));
        let _ = std::fs::remove_file(&dest);
        fetched.ok().map(|text| feed::beta_ahead(&text))
    }
}

impl Stores for LiveStores {
    fn now(&self) -> u64 {
        (self.now)()
    }

    fn records(&self) -> Vec<Delegation> {
        record::read_all(&self.data_dir.join(record::FOLDER))
    }

    fn events(&self, project: &str) -> Vec<Event> {
        history::load(&self.data_dir, Some(project)).unwrap_or_default()
    }

    fn reverts_armed(&self, project: &str, events: &[Event]) -> bool {
        revert::armed(&self.data_dir, project, events, self.now())
    }

    fn beta_ahead(&self) -> Option<bool> {
        let now = self.now();
        let mut kept = self.feed.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, ahead)) = kept.as_ref().copied() {
            if now.saturating_sub(at) < FEED_KEEP_SECS {
                return ahead;
            }
        }
        let ahead = self.read_feed();
        *kept = Some((now, ahead));
        ahead
    }

    fn issues_verified(&self, repo: &Repo, pull: u64, trusted: &[String]) -> bool {
        let Ok(linked) = self.github.pull_closing(repo, pull) else {
            return false;
        };
        !linked.is_empty()
            && linked.into_iter().all(|number| {
                self.github
                    .issue(repo, number, None)
                    .ok()
                    .and_then(|page| page.fresh())
                    .is_some_and(|issue| {
                        issue.labels.iter().any(|l| l == VERIFIED_LABEL)
                            || is_trusted(trusted, &issue.author)
                    })
            })
    }
}

fn plain(login: &str) -> String {
    login.trim().trim_end_matches("[bot]").to_ascii_lowercase()
}

pub fn is_trusted(trusted: &[String], login: &str) -> bool {
    let login = plain(login);
    !login.is_empty() && trusted.iter().any(|t| plain(t) == login)
}

pub fn trusted_of(config: &Config) -> Vec<String> {
    config
        .approvers
        .iter()
        .chain(config.author_apps.iter())
        .cloned()
        .collect()
}

pub fn repro_of(host: &dyn Host, repo: &Repo, config: &Config, sha: &str) -> bool {
    let name = config.bug_repro.check.trim();
    !name.is_empty()
        && verifier_app(config)
            .and_then(|app| host.check_by_app(repo, sha, name, app))
            .unwrap_or(false)
}

pub struct Runs<'a> {
    pub checks: &'a [CheckRun],
    pub repro: bool,
}

pub fn gate_facts(
    stores: &dyn Stores,
    config: &Config,
    repo: &Repo,
    pull: &GatePull,
    main: &str,
    changes: &Changes,
    runs: &Runs<'_>,
) -> Facts {
    let paths: Vec<&str> = changes.files.iter().map(|f| f.path.as_str()).collect();
    let mut facts = evidence::wired(&paths);
    let project = repo.full();
    let now = stores.now();
    facts.main = Some(main.to_string());
    let green = checks::judge(&config.checks.pr, runs.checks, 0, 1, &[]) == Checks::Green;
    facts.ci_green = green;
    facts.ci_main = green.then(|| main.to_string());
    facts.repro_checked = runs.repro;
    sources::fill(
        &mut facts,
        &review_of(&stores.records(), &pull.branch, &pull.head),
    );
    let trusted = trusted_of(config);
    facts.outside_author = !is_trusted(&trusted, &pull.author);
    facts.verified_issue = stores.issues_verified(repo, pull.number, &trusted);
    facts.beta_first = stores.beta_ahead() == Some(true);
    let events = stores.events(&project);
    let lines: u64 = changes.files.iter().map(|f| f.lines).sum();
    facts.caps_ok = sources::caps_ok(&config.caps, &events, now, lines);
    facts.auto_revert = stores.reverts_armed(&project, &events);
    facts.queued = config.train.batch >= 1;
    facts
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
