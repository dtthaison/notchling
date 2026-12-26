use crate::pages::clock::local_offset_secs;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE_NAME: &str = "delegate-claude-log.jsonl";

const DAY_SECS: f64 = 86_400.0;

pub const MAX_BYTES: u64 = 5 * 1024 * 1024;
pub const KEEP_LINES: usize = 10_000;

type Seen = HashMap<PathBuf, HashSet<(String, i64)>>;

static WRITE: Mutex<Option<Seen>> = Mutex::new(None);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub at: f64,
    pub account: String,
    pub email: String,
    pub model: Option<String>,
    pub session: Option<String>,
    pub tokens: Option<u64>,
    pub cost_usd: Option<f64>,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unknown: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Totals {
    pub jobs: u64,
    pub tokens: u64,
    pub cost_usd: f64,
}

pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE_NAME)
}

pub fn day_in(at: f64, offset_secs: i64) -> i64 {
    ((at + offset_secs as f64) / DAY_SECS).floor() as i64
}

pub fn day_of(at: f64) -> i64 {
    day_in(at, local_offset_secs(at))
}

pub fn load(file: &Path) -> Vec<Entry> {
    std::fs::read_to_string(file)
        .map(|text| {
            text.lines()
                .filter_map(|line| serde_json::from_str::<Entry>(line).ok())
                .collect()
        })
        .unwrap_or_default()
}

pub fn first_of_day(entries: &[Entry], account: &str, at: f64, zone: fn(f64) -> i64) -> bool {
    let day = day_in(at, zone(at));
    !entries
        .iter()
        .any(|e| e.account == account && day_in(e.at, zone(e.at)) == day)
}

fn rotate(file: &Path, max_bytes: u64, keep_lines: usize) -> std::io::Result<bool> {
    if std::fs::metadata(file)?.len() <= max_bytes {
        return Ok(false);
    }
    let text = std::fs::read_to_string(file)?;
    let lines: Vec<&str> = text.lines().collect();
    let kept = &lines[lines.len().saturating_sub(keep_lines)..];
    let temp = file.with_extension("jsonl.tmp");
    std::fs::write(&temp, format!("{}\n", kept.join("\n")))?;
    std::fs::rename(&temp, file)?;
    Ok(true)
}

pub fn append(file: &Path, entry: &Entry) -> std::io::Result<bool> {
    append_in(file, entry, local_offset_secs)
}

pub fn append_in(file: &Path, entry: &Entry, zone: fn(f64) -> i64) -> std::io::Result<bool> {
    let mut guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let seen = guard.get_or_insert_with(HashMap::new);
    let days = seen.entry(file.to_path_buf()).or_insert_with(|| {
        load(file)
            .iter()
            .map(|e| (e.account.clone(), day_in(e.at, zone(e.at))))
            .collect()
    });
    if !file.exists() {
        days.clear();
    }
    let key = (entry.account.clone(), day_in(entry.at, zone(entry.at)));
    let first = !days.contains(&key);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let line = serde_json::to_string(entry).map_err(std::io::Error::other)?;
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?;
    writeln!(out, "{line}")?;
    drop(out);
    days.insert(key);
    if rotate(file, MAX_BYTES, KEEP_LINES).unwrap_or(false) {
        seen.remove(file);
    }
    Ok(first)
}

pub fn totals(entries: &[Entry], account: &str) -> Totals {
    entries
        .iter()
        .filter(|e| e.account == account)
        .fold(Totals::default(), |mut sum, e| {
            sum.jobs += 1;
            sum.tokens += e.tokens.unwrap_or(0);
            sum.cost_usd += e.cost_usd.unwrap_or(0.0);
            sum
        })
}

#[cfg(test)]
#[path = "claude_log_tests.rs"]
mod tests;
