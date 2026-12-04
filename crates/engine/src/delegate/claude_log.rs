use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE_NAME: &str = "delegate-claude-log.jsonl";

const DAY_SECS: f64 = 86_400.0;

static WRITE: Mutex<()> = Mutex::new(());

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

pub fn day_of(at: f64) -> i64 {
    (at / DAY_SECS).floor() as i64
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

pub fn first_of_day(entries: &[Entry], account: &str, at: f64) -> bool {
    let day = day_of(at);
    !entries
        .iter()
        .any(|e| e.account == account && day_of(e.at) == day)
}

pub fn append(file: &Path, entry: &Entry) -> std::io::Result<bool> {
    let _guard = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let first = first_of_day(&load(file), &entry.account, entry.at);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let line = serde_json::to_string(entry).map_err(std::io::Error::other)?;
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?;
    writeln!(out, "{line}")?;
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
