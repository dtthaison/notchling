use crate::bots_build_outside::{unread, STORE_UNREAD};
use crate::bots_build_ports::BuildFailure;
use crate::bots_verify::post::queue::{auto_queued, Unread};
use notchling_work::bots::build_caps::{self, Scope};
use notchling_work::bots::preflight::{self, Preflight, Reason};
use notchling_work::bots::{BotStore, Detail, StoreError};
use notchling_work::github::{Error, GitHub, Page, Repo};
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiffStat {
    pub paths: Vec<String>,
    pub added: Vec<String>,
    pub files: u32,
    pub lines: u32,
    pub protected: Vec<String>,
    pub diff: String,
}

pub trait Diffs: Send + Sync {
    fn stat(&self, worktree: &Path, base: &str, head: &str) -> Result<DiffStat, BuildFailure>;
}

#[derive(Default)]
pub struct FakeDiffs {
    script: Mutex<VecDeque<Result<DiffStat, BuildFailure>>>,
}

impl FakeDiffs {
    pub fn new() -> Arc<FakeDiffs> {
        Arc::new(FakeDiffs::default())
    }

    pub fn enqueue(&self, reply: Result<DiffStat, BuildFailure>) {
        self.script
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(reply);
    }

    pub fn set(&self, reply: Result<DiffStat, BuildFailure>) {
        let mut script = self.script.lock().unwrap_or_else(|e| e.into_inner());
        script.clear();
        script.push_back(reply);
    }
}

impl Diffs for FakeDiffs {
    fn stat(&self, _worktree: &Path, _base: &str, _head: &str) -> Result<DiffStat, BuildFailure> {
        let mut script = self.script.lock().unwrap_or_else(|e| e.into_inner());
        match script.len() {
            0 => Err(BuildFailure {
                reason: "unscripted",
            }),
            1 => script.front().cloned().unwrap_or(Err(BuildFailure {
                reason: "unscripted",
            })),
            _ => script.pop_front().unwrap_or(Err(BuildFailure {
                reason: "unscripted",
            })),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate0 {
    Ready,
    Refused(Reason),
    Outside(&'static str),
    Failed,
}

pub trait Preflights: Send + Sync {
    fn check(&self, repo: &str, number: u64, pinned: Option<&str>) -> Gate0;

    fn merged(&self, _repo: &str, _pull: u64) -> Result<bool, &'static str> {
        Ok(false)
    }
}

pub struct GithubPreflight(pub Arc<dyn GitHub>, pub Option<Arc<BotStore>>);

impl Preflights for GithubPreflight {
    fn check(&self, repo: &str, number: u64, pinned: Option<&str>) -> Gate0 {
        let Ok(repo) = Repo::parse(repo) else {
            return Gate0::Failed;
        };
        let missed = Unread::default();
        let auto_queued = |actor: &str, n: u64| {
            let Some(store) = self.1.as_deref() else {
                return false;
            };
            let Ok(projects) = store.projects_for_repo(&repo.full()) else {
                return missed.or_false(Err(StoreError::Missing));
            };
            projects
                .iter()
                .any(|p| missed.or_false(auto_queued(store, p, &repo, actor, n)))
        };
        let adders = preflight::Adders {
            filed: &|_| false,
            by_policy: &|_| false,
            auto_queued: &auto_queued,
        };
        match preflight::check_filed(&*self.0, &repo, number, pinned, &adders) {
            Preflight::Ready(_) => Gate0::Ready,
            Preflight::Refused(_) if missed.seen() => Gate0::Outside(STORE_UNREAD),
            Preflight::Refused(reason) => Gate0::Refused(reason),
            Preflight::Failed(error) => unread(&error).map_or(Gate0::Failed, Gate0::Outside),
        }
    }

    fn merged(&self, repo: &str, pull: u64) -> Result<bool, &'static str> {
        let Ok(repo) = Repo::parse(repo) else {
            return Err("github_read");
        };
        match self.0.pull(&repo, pull, None) {
            Ok(Page::Fresh { value, .. }) => Ok(value.merged),
            Ok(_) => Err("github_read"),
            Err(Error::NotFound) => Ok(false),
            Err(error) => Err(unread(&error).unwrap_or("github_read")),
        }
    }
}

#[derive(Default)]
pub struct FakePreflight {
    script: Mutex<VecDeque<Gate0>>,
    asked: Mutex<Vec<(u64, Option<String>)>>,
}

impl FakePreflight {
    pub fn new() -> Arc<FakePreflight> {
        Arc::new(FakePreflight::default())
    }

    pub fn enqueue(&self, reply: Gate0) {
        self.script
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(reply);
    }

    pub fn asked(&self) -> Vec<(u64, Option<String>)> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Preflights for FakePreflight {
    fn check(&self, _repo: &str, number: u64, pinned: Option<&str>) -> Gate0 {
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((number, pinned.map(str::to_string)));
        let mut script = self.script.lock().unwrap_or_else(|e| e.into_inner());
        if script.len() > 1 {
            script.pop_front().unwrap_or(Gate0::Failed)
        } else {
            script.front().cloned().unwrap_or(Gate0::Ready)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpecView {
    pub kind: String,
    pub where_: Vec<String>,
    pub adds: Vec<String>,
    pub protected: Vec<String>,
    pub size: String,
    pub goal: String,
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

impl SpecView {
    pub fn parse(text: &str) -> Option<SpecView> {
        let value: Value = serde_json::from_str(text).ok()?;
        let text_of = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        Some(SpecView {
            kind: text_of("kind"),
            where_: strings(&value, "where"),
            adds: strings(&value, "adds"),
            protected: strings(&value, "protected"),
            size: text_of("size"),
            goal: text_of("goal"),
        })
    }
}

pub fn scope_gate(stat: &DiffStat, spec: &SpecView) -> Result<(), Detail> {
    if !(Scope {
        files: stat.files,
        lines: stat.lines,
    })
    .fits()
    {
        return Err(Detail::TooBig);
    }
    let outside = stat
        .paths
        .iter()
        .any(|p| !build_caps::inside(p, &spec.where_, &spec.adds));
    let fresh = stat
        .protected
        .iter()
        .any(|p| !spec.protected.iter().any(|known| known == p));
    if outside || fresh {
        return Err(Detail::Protected);
    }
    Ok(())
}

const UNCOUNTED: [&str; 4] = ["Cargo.lock", "pubspec.lock", "generated.rs", "/golden/"];

fn counted(path: &str) -> bool {
    !UNCOUNTED.iter().any(|u| path.contains(u))
        && !path.contains("/fixtures/")
        && !path.starts_with("crates/locale/src/generated/")
}

pub struct GitDiffs;

impl Diffs for GitDiffs {
    fn stat(&self, worktree: &Path, base: &str, head: &str) -> Result<DiffStat, BuildFailure> {
        let run = |args: &[&str]| -> Result<String, BuildFailure> {
            let out = std::process::Command::new("git")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_TERMINAL_PROMPT", "0")
                .arg("-C")
                .arg(worktree)
                .args(args)
                .output()
                .map_err(|_| BuildFailure { reason: "git" })?;
            if !out.status.success() {
                return Err(BuildFailure { reason: "git" });
            }
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        };
        let range = format!("{base}...{head}");
        let numstat = run(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--numstat",
            &range,
        ])?;
        let names = run(&[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--name-status",
            &range,
        ])?;
        let diff = run(&["diff", "--no-ext-diff", "--no-textconv", &range])?;
        let mut stat = DiffStat {
            diff,
            ..DiffStat::default()
        };
        for row in numstat.lines() {
            let mut cols = row.split('\t');
            let (added, removed, path) = (cols.next(), cols.next(), cols.next());
            let Some(path) = path else { continue };
            stat.paths.push(path.to_string());
            if counted(path) {
                stat.files += 1;
                let n = |c: Option<&str>| c.and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                stat.lines += n(added) + n(removed);
            }
        }
        for row in names.lines() {
            if let Some(path) = row.strip_prefix("A\t") {
                stat.added.push(path.to_string());
            }
        }
        let zones = notchling_work::bots::zone::ZoneSet::load(worktree);
        let existing: Vec<&str> = stat
            .paths
            .iter()
            .filter(|p| !stat.added.contains(p))
            .map(String::as_str)
            .collect();
        let adds: Vec<&str> = stat.added.iter().map(String::as_str).collect();
        stat.protected = notchling_work::bots::zone::protected(zones.as_ref(), &existing, &adds);
        Ok(stat)
    }
}

#[cfg(all(test, unix))]
#[path = "build_gates_git_tests.rs"]
mod git_tests;
