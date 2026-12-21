use super::config::branch_ok;
use super::model::{FileChange, MergedPull, Run};
use super::tier::weakens;
use crate::github::{timestamp, Error};
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

const TEXT_MAX: usize = 100;
const CLOSES_MAX: usize = 20;

pub(super) struct PullsPage {
    pub merged: Vec<(MergedPull, String)>,
    pub count: usize,
    pub oldest_updated: Option<u64>,
}

pub(super) struct RunsPage {
    pub runs: Vec<Run>,
    pub count: usize,
    pub total: u64,
}

fn json(text: &str) -> Result<Value, Error> {
    serde_json::from_str(text).map_err(|_| Error::Unreadable("not the expected JSON"))
}

fn cut(text: &str) -> String {
    text.chars().take(TEXT_MAX).collect()
}

fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name)?.as_str()
}

fn stamp(value: &Value, name: &str) -> Option<u64> {
    timestamp(text(value, name)?).ok()
}

fn closes_regex() -> Option<&'static Regex> {
    static CLOSES: OnceLock<Option<Regex>> = OnceLock::new();
    CLOSES
        .get_or_init(|| {
            Regex::new(r"(?i)\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?)\b:?\s+#(\d+)\b").ok()
        })
        .as_ref()
}

pub(super) fn closing_issues(title: &str, body: &str) -> Vec<u64> {
    let Some(regex) = closes_regex() else {
        return Vec::new();
    };
    let mut numbers: Vec<u64> = regex
        .captures_iter(title)
        .chain(regex.captures_iter(body))
        .filter_map(|c| c.get(1)?.as_str().parse::<u64>().ok())
        .filter(|n| *n > 0)
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    numbers.truncate(CLOSES_MAX);
    numbers
}

fn pull_row(row: &Value) -> Result<(u64, Option<(MergedPull, String)>), Error> {
    let bad = Error::Unreadable("a pull");
    let number = row
        .get("number")
        .and_then(Value::as_u64)
        .ok_or(bad.clone())?;
    let created = stamp(row, "created_at").ok_or(bad.clone())?;
    let updated = stamp(row, "updated_at").ok_or(bad.clone())?;
    let merged = match row.get("merged_at") {
        None | Some(Value::Null) => return Ok((updated, None)),
        Some(Value::String(s)) => timestamp(s).map_err(|_| bad.clone())?,
        Some(_) => return Err(bad),
    };
    let base = row
        .get("base")
        .and_then(|b| text(b, "ref"))
        .ok_or(Error::Unreadable("a pull base"))?;
    let title = text(row, "title").unwrap_or_default();
    let body = text(row, "body").unwrap_or_default();
    let pull = MergedPull {
        number,
        created,
        merged,
        closes: closing_issues(title, body),
    };
    Ok((updated, Some((pull, base.to_string()))))
}

pub(super) fn pulls(body: &str) -> Result<PullsPage, Error> {
    let value = json(body)?;
    let rows = value
        .as_array()
        .ok_or(Error::Unreadable("a list of pulls"))?;
    let mut page = PullsPage {
        merged: Vec::new(),
        count: rows.len(),
        oldest_updated: None,
    };
    for row in rows {
        let (updated, merged) = pull_row(row)?;
        page.oldest_updated = Some(page.oldest_updated.map_or(updated, |o| o.min(updated)));
        page.merged.extend(merged);
    }
    Ok(page)
}

fn run_row(row: &Value) -> Option<Run> {
    let id = row.get("id")?.as_u64()?;
    let sha = text(row, "head_sha")?;
    let created = stamp(row, "created_at")?;
    let attempt = row
        .get("run_attempt")
        .and_then(Value::as_u64)
        .map_or(1, |n| u32::try_from(n).unwrap_or(u32::MAX));
    Some(Run {
        id,
        workflow: cut(text(row, "name").unwrap_or("unknown")),
        sha: cut(sha),
        branch: cut(text(row, "head_branch").unwrap_or_default()),
        event: cut(text(row, "event").unwrap_or_default()),
        conclusion: text(row, "conclusion").map(cut),
        attempt,
        created,
        started: stamp(row, "run_started_at").unwrap_or(created),
        updated: stamp(row, "updated_at").unwrap_or(created),
    })
}

pub(super) fn runs(body: &str) -> Result<RunsPage, Error> {
    let value = json(body)?;
    let rows = value
        .get("workflow_runs")
        .and_then(Value::as_array)
        .ok_or(Error::Unreadable("a list of runs"))?;
    let total = value
        .get("total_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Ok(RunsPage {
        runs: rows.iter().filter_map(run_row).collect(),
        count: rows.len(),
        total,
    })
}

pub(super) fn issue_created(body: &str) -> Result<u64, Error> {
    let value = json(body)?;
    stamp(&value, "created_at").ok_or(Error::Unreadable("an issue"))
}

pub(super) fn default_branch(body: &str) -> Result<String, Error> {
    let value = json(body)?;
    text(&value, "default_branch")
        .filter(|b| branch_ok(b))
        .map(str::to_string)
        .ok_or(Error::Unreadable("the default branch"))
}

pub(super) struct PullInfo {
    pub title: String,
    pub commits: u32,
}

pub(super) struct FilesPage {
    pub files: Vec<FileChange>,
    pub count: usize,
}

pub(super) fn pull_info(body: &str) -> Result<PullInfo, Error> {
    let value = json(body)?;
    let commits = value
        .get("commits")
        .and_then(Value::as_u64)
        .ok_or(Error::Unreadable("a pull"))?;
    Ok(PullInfo {
        title: cut(text(&value, "title").unwrap_or_default()),
        commits: u32::try_from(commits).unwrap_or(u32::MAX),
    })
}

pub(super) fn pull_files(body: &str) -> Result<FilesPage, Error> {
    let value = json(body)?;
    let rows = value
        .as_array()
        .ok_or(Error::Unreadable("a list of files"))?;
    let files = rows
        .iter()
        .filter_map(|row| {
            let path = text(row, "filename")?;
            let lines = row.get("additions").and_then(Value::as_u64).unwrap_or(0)
                + row.get("deletions").and_then(Value::as_u64).unwrap_or(0);
            Some(FileChange {
                path: path.to_string(),
                previous: text(row, "previous_filename").map(str::to_string),
                added: text(row, "status") == Some("added"),
                removed: text(row, "status") == Some("removed"),
                weakened: weakens(text(row, "patch").unwrap_or_default()),
                lines,
            })
        })
        .collect();
    Ok(FilesPage {
        files,
        count: rows.len(),
    })
}
