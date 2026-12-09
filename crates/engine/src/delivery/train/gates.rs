use super::host::HostError;
use crate::delivery::config::Config;
use crate::delivery::model::FileChange;
use crate::delivery::tier::{Rules, Tier};
use crate::github::Repo;
use serde::Serialize;
use std::collections::BTreeMap;

pub const MAX_POSTS: usize = 10;
pub const CHECK: &str = "delivery-gate";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatePull {
    pub number: u64,
    pub head: String,
    pub draft: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub main: String,
    pub pulls: Vec<GatePull>,
}

pub type Standings = Vec<(u64, Result<Seen, HostError>)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    Posted(String),
    Missing(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    pub commits: u64,
    pub files: Vec<FileChange>,
    pub cut: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatePost {
    pub number: u64,
    pub head: String,
    pub main: String,
    pub branch: String,
    pub tier: Tier,
    pub summary: String,
}

pub trait Gates: Send + Sync {
    fn open(&self, repo: &Repo, config: &Config) -> Result<Open, HostError>;

    fn standing(
        &self,
        repo: &Repo,
        config: &Config,
        main: &str,
        pulls: &[GatePull],
    ) -> Result<Standings, HostError>;

    fn changes(&self, repo: &Repo, number: u64) -> Result<Changes, HostError>;

    fn post(&self, repo: &Repo, post: &GatePost) -> Result<(), HostError>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub pr: u64,
    pub head: String,
    pub tier: Option<String>,
    pub posted: bool,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pass {
    pub project: String,
    pub at: u64,
    pub main: String,
    pub rows: Vec<Row>,
    pub posted_now: usize,
    pub error: Option<String>,
}

impl Pass {
    pub fn failed(project: &str, at: u64, error: String) -> Pass {
        Pass {
            project: project.to_string(),
            at,
            main: String::new(),
            rows: Vec::new(),
            posted_now: 0,
            error: Some(error),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Memo {
    posted: BTreeMap<u64, (String, String, String)>,
}

impl Memo {
    fn has(&self, number: u64, head: &str, main: &str) -> Option<&str> {
        self.posted
            .get(&number)
            .filter(|(h, m, _)| h == head && m == main)
            .map(|(_, _, tier)| tier.as_str())
    }

    fn keep(&mut self, number: u64, head: &str, main: &str, tier: &str) {
        self.posted.insert(
            number,
            (head.to_string(), main.to_string(), tier.to_string()),
        );
    }

    fn only(&mut self, open: &[GatePull]) {
        self.posted
            .retain(|number, _| open.iter().any(|p| p.number == *number));
    }
}

fn row(pull: &GatePull, tier: Option<&str>, posted: bool, reason: &str) -> Row {
    Row {
        pr: pull.number,
        head: pull.head.clone(),
        tier: tier.map(str::to_string),
        posted,
        reason: reason.to_string(),
    }
}

fn summary(tier: Tier, changes: &Changes, main: &str) -> String {
    let lines: u64 = changes.files.iter().map(|f| f.lines).sum();
    let short: String = main.chars().take(7).collect();
    let cut = if changes.cut {
        " The file list was cut, so it is judged at the highest tier."
    } else {
        ""
    };
    format!(
        "{} by the project's tier rules at {short}: {} files, {lines} lines, {} commits.{cut} Posted by the Notchling daemon; it never approves or merges.",
        tier.name(),
        changes.files.len(),
        changes.commits,
    )
}

fn judged(rules: &Rules, changes: &Changes) -> Tier {
    if changes.cut {
        return Tier::T2;
    }
    rules.classify(&changes.files, changes.commits)
}

fn post_one(
    gates: &dyn Gates,
    repo: &Repo,
    config: &Config,
    rules: &Rules,
    main: &str,
    pull: &GatePull,
) -> Result<Tier, HostError> {
    let changes = gates.changes(repo, pull.number)?;
    let tier = judged(rules, &changes);
    let post = GatePost {
        number: pull.number,
        head: pull.head.clone(),
        main: main.to_string(),
        branch: config.branch.clone(),
        tier,
        summary: summary(tier, &changes, main),
    };
    gates.post(repo, &post)?;
    Ok(tier)
}

pub fn sweep(
    gates: &dyn Gates,
    repo: &Repo,
    config: &Config,
    rules_text: Option<&str>,
    memo: &mut Memo,
    at: u64,
) -> Pass {
    let project = repo.full();
    if config.phase == 0 {
        return Pass::failed(
            &project,
            at,
            "phase 0: the gate is not posted until the project's phase is 1".to_string(),
        );
    }
    let open = match gates.open(repo, config) {
        Ok(open) => open,
        Err(error) => return Pass::failed(&project, at, error.to_string()),
    };
    memo.only(&open.pulls);
    let rules = Rules::from_text(rules_text);
    let mut pass = Pass {
        project,
        at,
        main: open.main.clone(),
        rows: Vec::new(),
        posted_now: 0,
        error: None,
    };
    let mut wanted: Vec<&GatePull> = Vec::new();
    for pull in &open.pulls {
        if pull.draft {
            pass.rows.push(row(pull, None, false, "draft"));
        } else if let Some(tier) = memo.has(pull.number, &pull.head, &open.main) {
            pass.rows
                .push(row(pull, Some(tier), true, "already_posted"));
        } else {
            wanted.push(pull);
        }
    }
    let asked: Vec<GatePull> = wanted.iter().map(|p| (*p).clone()).collect();
    let seen = if asked.is_empty() {
        Vec::new()
    } else {
        match gates.standing(repo, config, &open.main, &asked) {
            Ok(seen) => seen,
            Err(error) => {
                pass.error = Some(error.to_string());
                for pull in wanted {
                    pass.rows.push(row(pull, None, false, "unavailable"));
                }
                return pass;
            }
        }
    };
    let mut stopped = false;
    for pull in wanted {
        let found = seen.iter().find(|(n, _)| *n == pull.number).map(|(_, s)| s);
        if stopped {
            pass.rows.push(row(pull, None, false, "waiting"));
            continue;
        }
        match found {
            Some(Ok(Seen::Posted(tier))) => {
                memo.keep(pull.number, &pull.head, &open.main, tier);
                pass.rows.push(row(pull, Some(tier), true, "posted"));
            }
            Some(Ok(Seen::Missing(why))) if why == "gate_app_not_set" => {
                pass.rows.push(row(pull, None, false, why));
            }
            Some(Ok(Seen::Missing(why))) if why == "gate_verdict_not_passed" => {
                pass.rows.push(row(pull, None, false, why));
            }
            Some(Ok(Seen::Missing(_))) => {
                if pass.posted_now >= MAX_POSTS {
                    pass.rows.push(row(pull, None, false, "queued"));
                    continue;
                }
                match post_one(gates, repo, config, &rules, &open.main, pull) {
                    Ok(tier) => {
                        memo.keep(pull.number, &pull.head, &open.main, tier.name());
                        pass.posted_now += 1;
                        pass.rows
                            .push(row(pull, Some(tier.name()), true, "posted_now"));
                    }
                    Err(error) => {
                        pass.error = Some(error.to_string());
                        pass.rows.push(row(pull, None, false, "unavailable"));
                        stopped = true;
                    }
                }
            }
            Some(Err(error)) => {
                pass.error = Some(error.to_string());
                pass.rows.push(row(pull, None, false, "unavailable"));
            }
            None => pass.rows.push(row(pull, None, false, "not_read")),
        }
    }
    pass.rows.sort_by_key(|r| r.pr);
    pass
}
