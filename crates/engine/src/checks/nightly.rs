use super::config::{sha256_hex, ResolvedSet};
use super::ledger::{Kind, Print, DAY_MS, MAX_KEY};
use super::repo::is_repo_key;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(crate) fn create_tables(db: &rusqlite::Connection) -> Result<(), String> {
    db.execute_batch("
         CREATE TABLE IF NOT EXISTS checks_windows (
             project TEXT NOT NULL, organization TEXT NOT NULL, start INTEGER NOT NULL, end INTEGER NOT NULL,
             PRIMARY KEY(project, organization));
         CREATE TABLE IF NOT EXISTS checks_runs (
             id TEXT PRIMARY KEY, project TEXT NOT NULL, organization TEXT NOT NULL, set_name TEXT NOT NULL,
             trigger TEXT NOT NULL, commit_sha TEXT NOT NULL, machine TEXT NOT NULL, started_ms INTEGER NOT NULL,
             finished_ms INTEGER, digest_day INTEGER, row_json TEXT NOT NULL);
         CREATE INDEX IF NOT EXISTS checks_runs_project ON checks_runs(project, organization, started_ms);").map_err(crate::store::sql_text)
}

pub const SET: &str = "nightly";
pub const MAX_CRASH: usize = 1024 * 1024;
pub const MAX_CRASHES: usize = 16;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Window {
    pub start: u16,
    pub end: u16,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            start: 60,
            end: 360,
        }
    }
}

fn minute(time: &str) -> Option<u16> {
    let (h, m) = time.split_once(':')?;
    if h.len() != 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m) = (h.parse::<u16>().ok()?, m.parse::<u16>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl Window {
    pub fn parse(start: &str, end: &str) -> Option<Self> {
        let w = Self {
            start: minute(start)?,
            end: minute(end)?,
        };
        (w.start != w.end).then_some(w)
    }

    pub fn times(self) -> Value {
        let time = |m: u16| format!("{:02}:{:02}", m / 60, m % 60);
        json!({"start":time(self.start),"end":time(self.end)})
    }

    pub fn remaining_secs(self, local_ms: i64) -> Option<u64> {
        if self.start >= 1440 || self.end >= 1440 || self.start == self.end {
            return None;
        }
        let now = local_ms.div_euclid(1000).rem_euclid(86400);
        let start = i64::from(self.start) * 60;
        let end = i64::from(self.end) * 60;
        let left = (end - now).rem_euclid(86400);
        (left > 0 && left <= (end - start).rem_euclid(86400)).then_some(left as u64)
    }

    pub fn end_instant(self, now_ms: i64, offset_secs: impl Fn(i64) -> Option<i64>) -> Option<i64> {
        let start = offset_secs(now_ms)?;
        let left = i64::try_from(self.remaining_secs(now_ms + start * 1000)?).ok()?;
        let guess = now_ms + left * 1000;
        let end = guess - (offset_secs(guess)? - start) * 1000;
        (end > now_ms).then_some(end)
    }

    pub fn night(self, local_ms: i64) -> i64 {
        local_ms
            .saturating_sub(i64::from(self.start) * 60_000)
            .div_euclid(DAY_MS)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conditions {
    pub local_ms: i64,
    pub idle: bool,
    pub on_power: bool,
    pub os: String,
}

impl Conditions {
    pub fn ready(&self, window: Window, manual: bool) -> bool {
        self.idle && self.on_power && (manual || window.remaining_secs(self.local_ms).is_some())
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Machine {
    pub node: String,
    pub name: String,
    pub organization: String,
    pub conditions: Conditions,
}

pub fn matches(selector: Option<&str>, name: &str, os: &str) -> bool {
    match selector {
        None => true,
        Some(s @ ("linux" | "macos" | "windows")) => s == os,
        Some(s) => s == name,
    }
}

pub fn assignments(
    set: &ResolvedSet,
    org: &str,
    machines: &[Machine],
    window: Window,
    manual: bool,
    already: impl Fn(usize, i64) -> bool,
) -> BTreeMap<usize, Vec<usize>> {
    let mut jobs = BTreeMap::<usize, Vec<usize>>::new();
    for (i, step) in set.steps.iter().enumerate() {
        let Some((index, machine)) = machines.iter().enumerate().find(|(_, m)| {
            !org.is_empty()
                && m.organization == org
                && m.conditions.ready(window, manual)
                && matches(step.machines.as_deref(), &m.name, &m.conditions.os)
        }) else {
            continue;
        };
        if manual || !already(i, window.night(machine.conditions.local_ms)) {
            jobs.entry(index).or_default().push(i);
        }
    }
    jobs
}

pub fn valid_repo(repo: &str) -> bool {
    repo.len() <= 150
        && is_repo_key(repo)
        && !repo.ends_with("/.")
        && !repo.ends_with("/..")
        && !repo.ends_with(".git")
}

pub fn approval(hash: &str, org: &str, repo: &str) -> String {
    sha256_hex(json!([SET, hash, org, repo]).to_string().as_bytes())
}

pub fn default_branch(repo: &str, metadata: &Value) -> Option<String> {
    if !valid_repo(repo)
        || !metadata["full_name"].as_str()?.eq_ignore_ascii_case(repo)
        || metadata["fork"] != false
    {
        return None;
    }
    let branch = metadata["default_branch"].as_str()?;
    if branch.len() > 255
        || !branch.split('/').all(|p| {
            !p.is_empty()
                && !p.starts_with('.')
                && !p.contains("..")
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
    {
        return None;
    }
    Some(branch.to_owned())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub repo: String,
    pub commit: String,
}

impl Pin {
    pub fn resolve(repo: &str, metadata: &Value, head: &Value) -> Option<Self> {
        let branch = default_branch(repo, metadata)?;
        if head["ref"] != format!("refs/heads/{branch}") || head["object"]["type"] != "commit" {
            return None;
        }
        let pin = Self {
            repo: repo.into(),
            commit: head["object"]["sha"].as_str()?.into(),
        };
        pin.valid().then_some(pin)
    }

    pub fn valid(&self) -> bool {
        valid_repo(&self.repo)
            && self.commit.len() == 40
            && self.commit.bytes().all(|b| b.is_ascii_hexdigit())
            && self.commit.bytes().any(|b| b != b'0')
    }

    pub fn checkout(&self) -> Option<Vec<Vec<String>>> {
        if !self.valid() {
            return None;
        }
        Some(vec![
            vec!["init".into(), "--quiet".into(), "--template=".into()],
            vec![
                "fetch".into(),
                "--quiet".into(),
                "--no-tags".into(),
                "--no-recurse-submodules".into(),
                format!("https://github.com/{}.git", self.repo),
                self.commit.clone(),
            ],
            vec![
                "checkout".into(),
                "--quiet".into(),
                "--detach".into(),
                self.commit.clone(),
                "--".into(),
            ],
        ])
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Finding {
    Mutant { file: String, function: String },
    Fuzz { target: String, hash: String },
}

pub fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_KEY
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

impl Finding {
    pub fn print(&self) -> Option<Print> {
        let (key, kind) = match self {
            Self::Mutant { file, function }
                if file.split('/').all(identifier) && function.split("::").all(identifier) =>
            {
                (format!("mutant:{file}:{function}"), Kind::Mutant)
            }
            Self::Fuzz { target, hash }
                if identifier(target)
                    && hash.len() == 64
                    && hash.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                (format!("fuzz:{target}:{hash}"), Kind::Fuzz)
            }
            _ => return None,
        };
        (key.len() <= MAX_KEY).then_some(Print {
            key,
            kind,
            coded: true,
        })
    }
}

pub fn mutant(line: &str) -> Option<Finding> {
    let line = line.trim();
    let line = line.strip_prefix("MISSED").unwrap_or(line).trim();
    let (location, change) = line.split_once(": ")?;
    let mut parts = location.split(':');
    let file = parts.next()?;
    parts.next()?.parse::<u32>().ok()?;
    let function = if let Some((_, name)) = change.rsplit_once(" in ") {
        name.split_whitespace().next()?
    } else {
        change.strip_prefix("replace ")?.split_whitespace().next()?
    };
    let finding = Finding::Mutant {
        file: file.into(),
        function: function.into(),
    };
    finding.print()?;
    Some(finding)
}

#[cfg(test)]
#[path = "nightly_tests.rs"]
mod tests;
