use crate::delivery_budget_spend::Spend;
use crate::delivery_ops::bot_checks::{posts_checks, VERIFIER};
use notchling_engine::delegate::record::{self, Delegation, Records};
use notchling_engine::delegate::record_cache;
use notchling_work::bots::review_state::ReviewRow;
use notchling_work::bots::verdict_state::VerdictRow;
use notchling_work::bots::verify::{issue_hash, Outcome};
use notchling_work::bots::{BotStore, Level};
use notchling_work::delivery::budget::{self, Use};
use notchling_work::delivery::config::Config;
use notchling_work::delivery::evidence::{self, Facts};
use notchling_work::delivery::links::linked_issues;
use notchling_work::delivery::revert;
use notchling_work::delivery::sources::{self, elsewhere, reviewed};
use notchling_work::delivery::train::checks::{self, CheckRun, Checks};
use notchling_work::delivery::train::gates::{Changes, GatePull, Reserved};
use notchling_work::delivery::train::history::{self, Event};
use notchling_work::delivery::train::host::HostError;
use notchling_work::github::{Error, GitHub, Issue, Repo};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    pub issues_verified: bool,
    pub passed: bool,
    pub fixes_a_bug: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unread;

pub trait Stores: Send + Sync {
    fn now(&self) -> u64;
    fn records(&self) -> Records;
    fn records_where(&self, keep: &dyn Fn(&Delegation) -> bool) -> Records {
        let mut read = self.records();
        read.list.retain(|r| keep(r));
        read
    }
    fn remotes(&self, _record: &Delegation) -> Vec<String> {
        Vec::new()
    }
    fn branch_of(&self, _record: &Delegation) -> Option<String> {
        None
    }
    fn events(&self, project: &str) -> Option<Vec<Event>>;
    fn reverts_armed(&self, project: &str, config: &Config, events: &[Event]) -> bool;
    fn bot_review(&self, repo: &Repo, pull: u64, head: &str) -> Result<Option<ReviewRow>, Unread>;
    fn standing(
        &self,
        _repo: &Repo,
        _pull: u64,
        _head: &str,
        _config: &Config,
    ) -> Result<Standing, HostError> {
        Ok(Standing::default())
    }
    fn verifier_ready(&self, _repo: &Repo) -> bool {
        false
    }
    fn spend(&self, _project: &str, _now: u64) -> Option<Vec<Use>> {
        None
    }
}

pub struct LiveStores {
    data_dir: PathBuf,
    github: Arc<dyn GitHub>,
    now: Arc<dyn Fn() -> u64 + Send + Sync>,
    spend: Option<Arc<dyn Spend>>,
    bots: Option<Arc<BotStore>>,
}

impl LiveStores {
    pub fn new(
        data_dir: PathBuf,
        github: Arc<dyn GitHub>,
        now: Arc<dyn Fn() -> u64 + Send + Sync>,
    ) -> LiveStores {
        LiveStores {
            data_dir,
            github,
            now,
            spend: None,
            bots: None,
        }
    }

    pub fn with_spend(mut self, spend: Arc<dyn Spend>) -> LiveStores {
        self.spend = Some(spend);
        self
    }

    pub fn with_bots(mut self, bots: Arc<BotStore>) -> LiveStores {
        self.bots = Some(bots);
        self
    }

    fn linked(&self, repo: &Repo, pull: u64) -> Result<Option<Vec<Issue>>, Error> {
        let links = linked_issues(self.github.as_ref(), repo, pull, None)?;
        if links.more {
            return Ok(None);
        }
        let mut issues = Vec::new();
        for number in links.issues {
            let issue = match self.github.issue(repo, number, None) {
                Err(Error::NotFound) => return Ok(None),
                read => read?.fresh().ok_or(Error::Unreadable("issue"))?,
            };
            if !issue.is_pull_request {
                issues.push(issue);
            }
        }
        Ok(Some(issues))
    }

    fn issue_verified(&self, repo: &Repo, issue: &Issue, config: &Config) -> bool {
        if is_trusted(&trusted_of(config), &issue.author) {
            return true;
        }
        self.verdict_now(repo, issue).is_some_and(|row| {
            row.outcome == Outcome::Reproduced.as_str()
                || (row.outcome == Outcome::Fits.as_str() && row.posting.allowed)
        })
    }

    fn verdict_now(&self, repo: &Repo, issue: &Issue) -> Option<VerdictRow> {
        let row = self
            .bots
            .as_ref()?
            .verdict(&repo.full(), issue.number)
            .ok()??;
        (row.issue_hash == issue_hash(&issue.title_hash, &issue.body_hash)).then_some(row)
    }

    fn reproduced(&self, repo: &Repo, issue: &Issue) -> bool {
        self.verdict_now(repo, issue)
            .is_some_and(|row| row.outcome == Outcome::Reproduced.as_str())
    }
}

impl Stores for LiveStores {
    fn now(&self) -> u64 {
        (self.now)()
    }

    fn spend(&self, project: &str, now: u64) -> Option<Vec<Use>> {
        self.spend.as_ref()?.uses(project, now)
    }

    fn records(&self) -> Records {
        self.records_where(&|_| true)
    }

    fn records_where(&self, keep: &dyn Fn(&Delegation) -> bool) -> Records {
        let read = record_cache::read_now(&self.data_dir.join(record::FOLDER));
        Records {
            list: read.list.iter().filter(|r| keep(r)).cloned().collect(),
            unread: read.unread,
        }
    }

    fn remotes(&self, record: &Delegation) -> Vec<String> {
        record
            .folder
            .as_deref()
            .map(record::git_remotes)
            .unwrap_or_default()
    }

    fn branch_of(&self, record: &Delegation) -> Option<String> {
        record.folder.as_deref().and_then(record::git_branch)
    }

    fn events(&self, project: &str) -> Option<Vec<Event>> {
        history::load(&self.data_dir, Some(project)).ok()
    }

    fn reverts_armed(&self, project: &str, config: &Config, events: &[Event]) -> bool {
        revert::runs(config) && revert::armed(&self.data_dir, project, events, self.now())
    }

    fn bot_review(&self, repo: &Repo, pull: u64, head: &str) -> Result<Option<ReviewRow>, Unread> {
        let Some(bots) = &self.bots else {
            return Ok(None);
        };
        if bots.repo_owner(&repo.full()).map_err(|_| Unread)?.is_none() {
            return Ok(None);
        }
        bots.review_of_head(&repo.full(), pull, head)
            .map_err(|_| Unread)
    }

    fn standing(
        &self,
        repo: &Repo,
        pull: u64,
        head: &str,
        config: &Config,
    ) -> Result<Standing, HostError> {
        let Some(issues) = self.linked(repo, pull)? else {
            return Ok(Standing::default());
        };
        let label = config.bug_repro.issue_label.trim();
        let links: Vec<u64> = issues.iter().map(|i| i.number).collect();
        let fixed: Vec<&Issue> = issues
            .iter()
            .filter(|i| !label.is_empty() && i.has_label(label))
            .collect();
        let bugs: Vec<u64> = fixed.iter().map(|i| i.number).collect();
        let row = self
            .bots
            .as_ref()
            .and_then(|bots| bots.head_pass(&repo.full(), pull, head).ok().flatten());
        Ok(Standing {
            issues_verified: !issues.is_empty()
                && issues.iter().all(|i| self.issue_verified(repo, i, config)),
            passed: row.is_some_and(|row| row.covers(&links, &bugs))
                && fixed.iter().all(|i| self.reproduced(repo, i)),
            fixes_a_bug: !bugs.is_empty(),
        })
    }

    fn verifier_ready(&self, repo: &Repo) -> bool {
        let Some(bots) = &self.bots else {
            return false;
        };
        if !matches!(bots.repo_owner(&repo.full()), Ok(Some(_))) {
            return false;
        }
        let ready = |project: &String| {
            let installed = bots.list_instances(Some(project), None).is_ok_and(|all| {
                all.iter()
                    .any(|i| i.bot == VERIFIER && i.level != Level::Off)
            });
            installed
                && bots
                    .list_triggers(VERIFIER, project)
                    .is_ok_and(|triggers| posts_checks(VERIFIER, &triggers))
        };
        bots.projects_for_repo(&repo.full())
            .is_ok_and(|projects| projects.iter().any(ready))
    }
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

struct Here {
    records: Vec<Delegation>,
    unread: bool,
    dropped_a_writer: bool,
}

fn records_here(stores: &dyn Stores, repo: &Repo, branch: &str, head: &str) -> Here {
    let (branch, head) = (branch.trim(), head.trim());
    let full = repo.full();
    let mut told: HashMap<Option<String>, bool> = HashMap::new();
    let Records {
        list: mut records,
        unread,
    } = stores.records_where(&|r| {
        r.on_head(head) || r.on_branch(branch) || (r.wrote() && r.ended.is_none())
    });
    for r in records
        .iter_mut()
        .filter(|r| r.wrote() && r.ended.is_none())
    {
        if let Some(now_on) = stores.branch_of(r) {
            r.also_on_branch(&now_on);
        }
    }
    let mut dropped_a_writer = false;
    records.retain(|r| {
        let same_head = !head.is_empty() && r.on_head(head);
        let named = !branch.is_empty() && r.on_branch(branch);
        let ours = same_head
            || !named
            || !*told
                .entry(r.folder.clone())
                .or_insert_with(|| elsewhere(&stores.remotes(r), &full));
        dropped_a_writer |= !ours && r.wrote();
        ours
    });
    Here {
        records,
        unread,
        dropped_a_writer,
    }
}

pub struct Runs<'a> {
    pub checks: &'a [CheckRun],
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
) -> Result<Facts, HostError> {
    let paths: Vec<&str> = changes.files.iter().map(|f| f.path.as_str()).collect();
    let mut facts = evidence::wired(&paths);
    let project = repo.full();
    let now = stores.now();
    facts.main = Some(main.to_string());
    let green = checks::judge(&config.checks.pr, runs.checks, 0, 1, &[]) == Checks::Green;
    facts.ci_green = green;
    facts.ci_main = green.then(|| main.to_string());
    let standing = stores.standing(repo, pull.number, &pull.head, config)?;
    facts.repro_checked = standing.passed;
    facts.fixes_a_bug = standing.fixes_a_bug;
    facts.verified_issue = standing.issues_verified;
    facts.trusted_author = is_trusted(&trusted_of(config), &pull.author);
    let row = stores.bot_review(repo, pull.number, &pull.head);
    let here = records_here(stores, repo, &pull.branch, &pull.head);
    let found = row.as_ref().ok().and_then(Option::as_ref);
    let mut review = reviewed(&here.records, &pull.branch, &pull.head, found);
    let age = pull.created.map(|at| now.saturating_sub(at) as f64);
    let young = age.is_some_and(|age| age < record::KEEP_SECS / 2.0);
    review.no_record &= facts.trusted_author && young;
    if here.unread || here.dropped_a_writer || !young {
        review.author_model = None;
        review.no_record = false;
    }
    if row.is_err() {
        review.reviewer_model = None;
        review.approved = false;
    }
    sources::fill(&mut facts, &review);
    let lines: u64 = changes.files.iter().map(|f| f.lines).sum();
    if let Some(events) = stores.events(&project) {
        facts.caps_ok = sources::caps_ok(&config.caps, &events, now, lines, runs.reserved);
        facts.auto_revert = stores.reverts_armed(&project, config, &events);
    }
    facts.budget_held = budget::held(&config.budget, stores.spend(&project, now).as_deref(), now);
    facts.queued = config.train.batch >= 1;
    Ok(facts)
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
