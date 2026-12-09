use crate::delivery::config::Quarantine as Limits;
use crate::delivery::date::{ymd, DAY};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_BYTES: usize = 64 * 1024;
pub const MAX_ENTRIES: usize = 200;
const EVIDENCE_MAX: usize = 20;
const FIELD_MAX: usize = 300;
const URL_MAX: usize = 500;
const SCHEME: &str = "https://";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub test: String,
    pub check: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    pub issue: u64,
    pub added: String,
    pub expires: String,
    #[serde(default)]
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Unreadable(String),
    TooLarge,
    Cap(u32),
    Duplicate,
    NoIssue,
    NeedsTwoAttempts,
    BadField(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct New {
    pub test: String,
    pub check: String,
    pub os: Option<String>,
    pub issue: u64,
    pub evidence: Vec<String>,
}

fn key(entry: &Entry) -> (&str, &str, Option<&str>) {
    (
        entry.test.as_str(),
        entry.check.as_str(),
        entry.os.as_deref(),
    )
}

fn sorted(mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.sort_by(|a, b| key(a).cmp(&key(b)));
    entries
}

pub fn parse(text: &str) -> Result<Vec<Entry>, Refusal> {
    if text.len() > MAX_BYTES {
        return Err(Refusal::TooLarge);
    }
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let entries: Vec<Entry> =
        serde_json::from_str(text).map_err(|e| Refusal::Unreadable(e.to_string()))?;
    if entries.len() > MAX_ENTRIES {
        return Err(Refusal::TooLarge);
    }
    for entry in &entries {
        shaped(entry)?;
    }
    Ok(entries)
}

fn shaped(entry: &Entry) -> Result<(), Refusal> {
    field_ok("test", &entry.test)?;
    field_ok("check", &entry.check)?;
    if let Some(os) = &entry.os {
        field_ok("os", os)?;
    }
    if entry.issue == 0 {
        return Err(Refusal::NoIssue);
    }
    if !date_ok(&entry.added) {
        return Err(Refusal::BadField("added"));
    }
    if !date_ok(&entry.expires) {
        return Err(Refusal::BadField("expires"));
    }
    if entry.evidence.len() > EVIDENCE_MAX || !entry.evidence.iter().all(|url| url_ok(url)) {
        return Err(Refusal::BadField("evidence"));
    }
    Ok(())
}

pub fn describe(refusal: &Refusal) -> String {
    match refusal {
        Refusal::Unreadable(why) => format!("the quarantine file can't be read: {why}"),
        Refusal::TooLarge => format!(
            "the quarantine file is over {} KiB or lists over {MAX_ENTRIES} tests",
            MAX_BYTES / 1024
        ),
        Refusal::Cap(max) => format!("the quarantine already holds the most tests allowed ({max})"),
        Refusal::Duplicate => "the test is already quarantined".to_string(),
        Refusal::NoIssue => "a quarantined test needs an issue".to_string(),
        Refusal::NeedsTwoAttempts => {
            "a flake needs two different runs as evidence before it is quarantined".to_string()
        }
        Refusal::BadField(name) => format!("the quarantine entry's {name} is not usable"),
    }
}

pub fn render(entries: &[Entry]) -> String {
    let mut text = serde_json::to_string_pretty(&sorted(entries.to_vec()))
        .unwrap_or_else(|_| "[]".to_string());
    text.push('\n');
    text
}

fn field_ok(name: &'static str, text: &str) -> Result<(), Refusal> {
    let long = text.chars().count() >= FIELD_MAX;
    if text.is_empty() || long || text.chars().any(char::is_control) {
        return Err(Refusal::BadField(name));
    }
    Ok(())
}

fn url_ok(url: &str) -> bool {
    url.len() > SCHEME.len()
        && url.len() <= URL_MAX
        && url.starts_with(SCHEME)
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn evidence_ok(list: &[String]) -> Result<Vec<String>, Refusal> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for url in list {
        if url_ok(url) && seen.insert(url.as_str()) {
            out.push(url.clone());
        }
    }
    if out.len() < 2 {
        return Err(Refusal::NeedsTwoAttempts);
    }
    Ok(out)
}

fn date_ok(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 {
        return false;
    }
    let shaped = bytes.iter().enumerate().all(|(i, b)| {
        if i == 4 || i == 7 {
            *b == b'-'
        } else {
            b.is_ascii_digit()
        }
    });
    shaped
        && text[5..7]
            .parse::<u32>()
            .is_ok_and(|m| (1..=12).contains(&m))
        && text[8..10]
            .parse::<u32>()
            .is_ok_and(|d| (1..=31).contains(&d))
}

fn is_expired(entry: &Entry, now: u64) -> bool {
    !date_ok(&entry.expires) || ymd(now).as_str() >= entry.expires.as_str()
}

pub fn add(entries: &[Entry], new: New, now: u64, cfg: &Limits) -> Result<Vec<Entry>, Refusal> {
    if new.issue == 0 {
        return Err(Refusal::NoIssue);
    }
    let evidence = evidence_ok(&new.evidence)?;
    field_ok("test", &new.test)?;
    field_ok("check", &new.check)?;
    if let Some(os) = &new.os {
        field_ok("os", os)?;
    }
    let same = |e: &Entry| e.test == new.test && e.check == new.check && e.os == new.os;
    if entries.iter().any(|e| same(e) && !is_expired(e, now)) {
        return Err(Refusal::Duplicate);
    }
    let mut out: Vec<Entry> = entries.iter().filter(|e| !same(e)).cloned().collect();
    let days = u64::from(cfg.days).saturating_mul(DAY);
    out.push(Entry {
        test: new.test,
        check: new.check,
        os: new.os,
        issue: new.issue,
        added: ymd(now),
        expires: ymd(now.saturating_add(days)),
        evidence,
    });
    if usize::try_from(cfg.max).is_ok_and(|max| out.len() > max) {
        return Err(Refusal::Cap(cfg.max));
    }
    Ok(sorted(out))
}

pub fn expired(entries: &[Entry], now: u64) -> Vec<&Entry> {
    entries.iter().filter(|e| is_expired(e, now)).collect()
}

pub fn is_quarantined(
    entries: &[Entry],
    test: &str,
    check: &str,
    os: Option<&str>,
    now: u64,
) -> bool {
    entries.iter().any(|e| {
        e.test == test
            && e.check == check
            && (e.os.is_none() || e.os.as_deref() == os)
            && !is_expired(e, now)
    })
}

pub fn remove(entries: &[Entry], tests: &[String]) -> Vec<Entry> {
    entries
        .iter()
        .filter(|e| !tests.contains(&e.test))
        .cloned()
        .collect()
}
