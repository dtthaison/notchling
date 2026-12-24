use crate::delivery_budget_spend::Spend;
use notchling_engine::app_update::feed;
use notchling_engine::delegate::record::{self, Delegation};
use notchling_engine::machines::release_download::ReleaseDownloads;
use notchling_work::delivery::budget::{self, Use};
use notchling_work::delivery::config::Config;
use notchling_work::delivery::evidence::{self, Facts};
use notchling_work::delivery::revert;
use notchling_work::delivery::sources::{self, review_of};
use notchling_work::delivery::train::checks::{self, CheckRun, Checks};
use notchling_work::delivery::train::gates::{Changes, GatePull, Reserved};
use notchling_work::delivery::train::github::verifier_app;
use notchling_work::delivery::train::history::{self, Event};
use notchling_work::delivery::train::host::Host;
use notchling_work::github::{GitHub, Repo, TimelineEvent};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const VERIFIED_LABEL: &str = "notchling:verified";
pub const FEED_KEEP_SECS: u64 = 600;

pub trait Stores: Send + Sync {
    fn now(&self) -> u64;
    fn records(&self) -> Vec<Delegation>;
    fn events(&self, project: &str) -> Option<Vec<Event>>;
    fn reverts_armed(&self, project: &str, config: &Config, events: &[Event]) -> bool;
    fn beta_ahead(&self, feed: &str) -> Option<bool>;
    fn issues_verified(&self, repo: &Repo, pull: u64, config: &Config) -> bool;
    fn spend(&self, _project: &str, _now: u64) -> Option<Vec<Use>> {
        None
    }
}

pub struct LiveStores {
    data_dir: PathBuf,
    github: Arc<dyn GitHub>,
    downloads: Arc<dyn ReleaseDownloads>,
    now: Arc<dyn Fn() -> u64 + Send + Sync>,
    feed: Mutex<std::collections::BTreeMap<String, (u64, Option<bool>)>>,
    spend: Option<Arc<dyn Spend>>,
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
            feed: Mutex::new(std::collections::BTreeMap::new()),
            spend: None,
        }
    }

    pub fn with_spend(mut self, spend: Arc<dyn Spend>) -> LiveStores {
        self.spend = Some(spend);
        self
    }

    fn read_feed(&self, url: &str) -> Option<bool> {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let scratch = self.data_dir.join("updates");
        std::fs::create_dir_all(&scratch).ok()?;
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dest = scratch.join(format!(".appcast-delivery-{n}.xml"));
        let fetched = self
            .downloads
            .fetch(url, &dest, feed::MAX_FEED)
            .and_then(|()| std::fs::read_to_string(&dest).map_err(|e| e.to_string()));
        let _ = std::fs::remove_file(&dest);
        fetched.ok().map(|text| feed::beta_ahead(&text))
    }
}

impl Stores for LiveStores {
    fn now(&self) -> u64 {
        (self.now)()
    }

    fn spend(&self, project: &str, now: u64) -> Option<Vec<Use>> {
        self.spend.as_ref()?.uses(project, now)
    }

    fn records(&self) -> Vec<Delegation> {
        record::read_all(&self.data_dir.join(record::FOLDER))
    }

    fn events(&self, project: &str) -> Option<Vec<Event>> {
        history::load(&self.data_dir, Some(project)).ok()
    }

    fn reverts_armed(&self, project: &str, config: &Config, events: &[Event]) -> bool {
        revert::runs(config) && revert::armed(&self.data_dir, project, events, self.now())
    }

    fn beta_ahead(&self, url: &str) -> Option<bool> {
        let now = self.now();
        let kept = self
            .feed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(url)
            .copied();
        if let Some((at, ahead)) = kept {
            if now.saturating_sub(at) < FEED_KEEP_SECS {
                return ahead;
            }
        }
        let ahead = self.read_feed(url);
        self.feed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(url.to_string(), (now, ahead));
        ahead
    }

    fn issues_verified(&self, repo: &Repo, pull: u64, config: &Config) -> bool {
        let Some(verifier) = verifier_app(config) else {
            return false;
        };
        let Ok(linked) = self.github.pull_closing(repo, pull) else {
            return false;
        };
        !linked.is_empty()
            && linked.into_iter().all(|number| {
                timeline_of(self.github.as_ref(), repo, number)
                    .is_some_and(|events| verified_by(&events, verifier, &config.author_apps))
            })
    }
}

const TIMELINE_PAGES: u32 = 10;
const TIMELINE_PAGE_SIZE: usize = 100;

fn timeline_of(github: &dyn GitHub, repo: &Repo, number: u64) -> Option<Vec<TimelineEvent>> {
    let mut events = Vec::new();
    for page in 1..=TIMELINE_PAGES {
        let got = github.issue_timeline(repo, number, page).ok()?.fresh()?;
        let full = got.count >= TIMELINE_PAGE_SIZE;
        events.extend(got.events);
        if !full {
            return Some(events);
        }
    }
    None
}

pub fn verified_by(events: &[TimelineEvent], verifier: u64, author_apps: &[String]) -> bool {
    let last = events.iter().rev().find(|e| {
        (e.event == "labeled" || e.event == "unlabeled")
            && e.label.as_deref() == Some(VERIFIED_LABEL)
    });
    last.is_some_and(|e| {
        e.event == "labeled"
            && e.app_id == Some(verifier)
            && !e
                .actor
                .as_deref()
                .is_some_and(|actor| is_trusted(author_apps, actor))
    })
}

fn plain(login: &str) -> String {
    login.trim().to_ascii_lowercase()
}

pub fn is_trusted(trusted: &[String], login: &str) -> bool {
    let login = plain(login);
    !login.is_empty() && login != "[bot]" && trusted.iter().any(|t| plain(t) == login)
}

pub fn trusted_of(config: &Config) -> Vec<String> {
    config
        .approvers
        .iter()
        .chain(config.author_apps.iter())
        .cloned()
        .collect()
}

pub fn beta_first(stores: &dyn Stores, config: &Config) -> bool {
    config
        .release_feed
        .as_deref()
        .is_some_and(|url| stores.beta_ahead(url) == Some(true))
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
    pub reserved: Reserved,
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
    facts.trusted_author = is_trusted(&trusted_of(config), &pull.author);
    facts.verified_issue = stores.issues_verified(repo, pull.number, config);
    facts.beta_first = beta_first(stores, config);
    let lines: u64 = changes.files.iter().map(|f| f.lines).sum();
    if let Some(events) = stores.events(&project) {
        facts.caps_ok = sources::caps_ok(&config.caps, &events, now, lines, runs.reserved);
        facts.auto_revert = stores.reverts_armed(&project, config, &events);
    }
    facts.budget_held = budget::held(&config.budget, stores.spend(&project, now).as_deref(), now);
    facts.queued = config.train.batch >= 1;
    facts
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
