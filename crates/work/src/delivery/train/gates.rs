use super::host::HostError;
use crate::delivery::autonomy::{Conditions, Level};
use crate::delivery::config::Config;
use crate::delivery::evidence::{self, Blocker, Facts};
use crate::delivery::model::FileChange;
use crate::delivery::tier::{Rules, Tier};
use crate::github::Repo;
use notchling_locale::settings as words;
use serde::Serialize;
use std::collections::BTreeMap;

pub const MAX_POSTS: usize = 10;
pub const RECHECK_SECS: u64 = 600;
pub const CHECK: &str = "delivery-gate";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    pub level: Level,
    pub conditions: Conditions,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatePull {
    pub number: u64,
    pub head: String,
    pub draft: bool,
    pub branch: String,
    pub author: String,
    pub created: Option<u64>,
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
    pub merge: bool,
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

    fn changes(&self, repo: &Repo, number: u64, head: &str) -> Result<Changes, HostError>;

    fn facts(
        &self,
        _repo: &Repo,
        _pull: &GatePull,
        _main: &str,
        changes: &Changes,
        _reserved: Reserved,
    ) -> Result<Facts, HostError> {
        let paths: Vec<&str> = changes.files.iter().map(|f| f.path.as_str()).collect();
        Ok(evidence::wired(&paths))
    }

    fn post(&self, repo: &Repo, post: &GatePost) -> Result<(), HostError>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub pr: u64,
    pub head: String,
    pub tier: Option<String>,
    pub posted: bool,
    pub merges: bool,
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

#[derive(Clone, Debug)]
struct Kept {
    head: String,
    main: String,
    tier: String,
    merge: bool,
    summary: String,
    at: u64,
}

impl Kept {
    fn new(pull: &GatePull, main: &str, tier: &str, merge: bool, at: u64) -> Kept {
        Kept {
            head: pull.head.clone(),
            main: main.to_string(),
            tier: tier.to_string(),
            merge,
            summary: String::new(),
            at,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Memo {
    posted: BTreeMap<u64, Kept>,
}

impl Memo {
    fn has(&self, number: u64, head: &str, main: &str, at: u64) -> Option<(&str, bool)> {
        self.posted
            .get(&number)
            .filter(|k| k.head == head && k.main == main)
            .filter(|k| at.saturating_sub(k.at) < RECHECK_SECS)
            .map(|k| (k.tier.as_str(), k.merge))
    }

    fn same_waiting(&self, number: u64, head: &str, main: &str, summary: &str) -> bool {
        self.posted
            .get(&number)
            .is_some_and(|k| !k.merge && k.head == head && k.main == main && k.summary == summary)
    }

    fn remember(&mut self, number: u64, kept: Kept) {
        self.posted.insert(number, kept);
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
        merges: false,
        reason: reason.to_string(),
    }
}

fn merging(mut row: Row, merge: bool) -> Row {
    row.merges = merge;
    row
}

fn short(main: &str) -> String {
    main.chars().take(7).collect()
}

fn summary(tier: Tier, changes: &Changes, main: &str) -> String {
    let lines: u64 = changes.files.iter().map(|f| f.lines).sum();
    let short = short(main);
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

fn sentence(text: &str) -> String {
    let text = text.trim();
    if text.ends_with('.') {
        text.to_string()
    } else {
        format!("{text}.")
    }
}

pub fn missing(
    config: &Config,
    policy: &Policy,
    tier: Tier,
    always: bool,
    facts: &Facts,
) -> Vec<String> {
    let verdict = evidence::judge(
        config,
        &policy.conditions,
        tier,
        policy.level,
        always,
        facts,
    );
    let mut why: Vec<String> = Vec::new();
    if policy.level == Level::Ask {
        why.push(sentence(words::gate_level_ask()));
    }
    for blocker in &verdict.blockers {
        match blocker {
            Blocker::Evidence => why.extend(verdict.missing.iter().map(|i| sentence(i.title()))),
            other => why.push(sentence(other.title_at(policy.level))),
        }
    }
    why
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reserved {
    pub merges: u64,
    pub lines: u64,
}

impl Reserved {
    fn with(self, lines: u64) -> Reserved {
        Reserved {
            merges: self.merges.saturating_add(1),
            lines: self.lines.saturating_add(lines),
        }
    }
}

struct Ctx<'a> {
    gates: &'a dyn Gates,
    repo: &'a Repo,
    config: &'a Config,
    rules: &'a Rules,
    policy: &'a Policy,
    main: &'a str,
    at: u64,
    reserved: std::cell::Cell<Reserved>,
}

fn lines_of(changes: &Changes) -> u64 {
    changes
        .files
        .iter()
        .fold(0u64, |sum, f| sum.saturating_add(f.lines))
}

pub struct Under<'a> {
    pub gates: &'a dyn Gates,
    pub repo: &'a Repo,
    pub config: &'a Config,
    pub rules: &'a Rules,
    pub main: &'a str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assessed {
    pub changes: Changes,
    pub facts: Facts,
    pub tier: Tier,
    pub always: bool,
    pub missing: Vec<String>,
}

fn has_a_test(rules: &Rules, changes: &Changes) -> bool {
    changes
        .files
        .iter()
        .any(|f| rules.is_test(&f.path) && !f.removed && f.lines > 0)
}

pub fn assess(
    under: &Under,
    policy: &Policy,
    pull: &GatePull,
    reserved: Reserved,
) -> Result<Assessed, HostError> {
    let changes = under.gates.changes(under.repo, pull.number, &pull.head)?;
    let mut facts = under
        .gates
        .facts(under.repo, pull, under.main, &changes, reserved)?;
    if facts.fixes_a_bug && !has_a_test(under.rules, &changes) {
        facts.repro_checked = false;
    }
    let tier = if !facts.trusted_author {
        Tier::T2
    } else {
        judged(under.rules, &changes)
    };
    let always = !facts.trusted_author || changes.cut || under.rules.always_waits(&changes.files);
    let mut why = missing(under.config, policy, tier, always, &facts);
    if changes.cut {
        why.push(words::gate_file_list_cut().to_string());
    }
    Ok(Assessed {
        changes,
        facts,
        tier,
        always,
        missing: why,
    })
}

fn assess_in_turn(ctx: &Ctx, pull: &GatePull) -> Result<Assessed, HostError> {
    let under = Under {
        gates: ctx.gates,
        repo: ctx.repo,
        config: ctx.config,
        rules: ctx.rules,
        main: ctx.main,
    };
    let found = assess(&under, ctx.policy, pull, ctx.reserved.get())?;
    if found.missing.is_empty() {
        ctx.reserved
            .set(ctx.reserved.get().with(lines_of(&found.changes)));
    }
    Ok(found)
}

fn post_one(ctx: &Ctx, memo: &mut Memo, pull: &GatePull) -> Result<(Tier, bool, bool), HostError> {
    let Ctx {
        gates,
        repo,
        config,
        main,
        at,
        ..
    } = *ctx;
    let Assessed {
        changes,
        tier,
        missing: why,
        ..
    } = assess_in_turn(ctx, pull)?;
    let merge = why.is_empty();
    let summary = if merge {
        summary(tier, &changes, main)
    } else {
        words::gate_waiting_summary(tier.name(), &short(main), &why.join(" "))
    };
    if !merge && memo.same_waiting(pull.number, &pull.head, main, &summary) {
        let mut kept = Kept::new(pull, main, tier.name(), false, at);
        kept.summary = summary;
        memo.remember(pull.number, kept);
        return Ok((tier, false, false));
    }
    let post = GatePost {
        number: pull.number,
        head: pull.head.clone(),
        main: main.to_string(),
        branch: config.branch.clone(),
        tier,
        merge,
        summary: summary.clone(),
    };
    gates.post(repo, &post)?;
    let mut kept = Kept::new(pull, main, tier.name(), merge, at);
    kept.summary = summary;
    memo.remember(pull.number, kept);
    Ok((tier, merge, true))
}

pub fn sweep(
    gates: &dyn Gates,
    repo: &Repo,
    config: &Config,
    rules_text: Option<&str>,
    policy: &Policy,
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
    let mut reserved = Reserved::default();
    for pull in &open.pulls {
        if pull.draft {
            pass.rows.push(row(pull, None, false, "draft"));
        } else if let Some((tier, merge)) = memo.has(pull.number, &pull.head, &open.main, at) {
            if merge {
                let lines = gates
                    .changes(repo, pull.number, &pull.head)
                    .map_or(u64::MAX, |c| lines_of(&c));
                reserved = reserved.with(lines);
            }
            let seen = row(pull, Some(tier), true, "already_posted");
            pass.rows.push(merging(seen, merge));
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
    let ctx = Ctx {
        gates,
        repo,
        config,
        rules: &rules,
        policy,
        main: &open.main,
        at,
        reserved: std::cell::Cell::new(reserved),
    };
    let mut stopped = false;
    for pull in wanted {
        let found = seen.iter().find(|(n, _)| *n == pull.number).map(|(_, s)| s);
        if stopped {
            pass.rows.push(row(pull, None, false, "waiting"));
            continue;
        }
        let post = match found {
            Some(Ok(Seen::Posted(tier))) => match assess_in_turn(&ctx, pull) {
                Ok(found) if found.missing.is_empty() => {
                    memo.remember(pull.number, Kept::new(pull, &open.main, tier, true, at));
                    let seen = row(pull, Some(tier), true, "posted");
                    pass.rows.push(merging(seen, true));
                    false
                }
                Ok(_) => true,
                Err(error) => {
                    pass.error = Some(error.to_string());
                    pass.rows.push(row(pull, None, false, "unavailable"));
                    false
                }
            },
            Some(Ok(Seen::Missing(why))) if why == "gate_app_not_set" => {
                pass.rows.push(row(pull, None, false, why));
                false
            }
            Some(Ok(Seen::Missing(why))) if why == "gate_verdict_not_passed" => {
                pass.rows.push(row(pull, None, false, why));
                false
            }
            Some(Ok(Seen::Missing(_))) => true,
            Some(Err(error)) => {
                pass.error = Some(error.to_string());
                pass.rows.push(row(pull, None, false, "unavailable"));
                false
            }
            None => {
                pass.rows.push(row(pull, None, false, "not_read"));
                false
            }
        };
        if !post {
            continue;
        }
        if pass.posted_now >= MAX_POSTS {
            pass.rows.push(row(pull, None, false, "queued"));
            continue;
        }
        match post_one(&ctx, memo, pull) {
            Ok((tier, merge, fresh)) => {
                let reason = if fresh {
                    "posted_now"
                } else {
                    "waiting_for_evidence"
                };
                pass.posted_now += usize::from(fresh);
                let seen = row(pull, Some(tier.name()), true, reason);
                pass.rows.push(merging(seen, merge));
            }
            Err(error) => {
                pass.error = Some(error.to_string());
                pass.rows.push(row(pull, None, false, "unavailable"));
                stopped = true;
            }
        }
    }
    pass.rows.sort_by_key(|r| r.pr);
    pass
}
