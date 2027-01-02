use crate::providers::usage::{GroupedGroup, GroupedUsage, UsageWindow};
use crate::sessions::iso::parse_iso_ms;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

pub const SOURCE: &str = "cli";
pub const OLDEST: (u32, u32, u32) = (1, 1, 11);
pub const SUBCOMMAND_FROM: (u32, u32, u32) = (1, 5, 22);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshError {
    NoAgy,
    AgyTooOld,
    SignIn,
    NotEligible,
    ApiKey,
    Network,
    Timeout,
    TurnStarted,
    WrongAccount,
    LiveChanged,
    InUse,
    Busy,
    Cooldown,
    BadOutput,
    Active,
    NoAccount,
    Cancelled,
    Failed,
    NotIsolated,
    NoLiveLogin,
    UnsupportedOs,
}

impl RefreshError {
    pub fn code(self) -> &'static str {
        match self {
            RefreshError::NoAgy => "no_agy",
            RefreshError::AgyTooOld => "agy_too_old",
            RefreshError::SignIn => "sign_in",
            RefreshError::NotEligible => "not_eligible",
            RefreshError::ApiKey => "api_key",
            RefreshError::Network => "network",
            RefreshError::Timeout => "timeout",
            RefreshError::TurnStarted => "turn_started",
            RefreshError::WrongAccount => "wrong_account",
            RefreshError::LiveChanged => "live_changed",
            RefreshError::InUse => "in_use",
            RefreshError::Busy => "busy",
            RefreshError::Cooldown => "cooldown",
            RefreshError::BadOutput => "bad_output",
            RefreshError::Active => "active",
            RefreshError::NoAccount => "no_account",
            RefreshError::Cancelled => "cancelled",
            RefreshError::Failed => "failed",
            RefreshError::NotIsolated => "agy_not_isolated",
            RefreshError::NoLiveLogin => "no_live_login",
            RefreshError::UnsupportedOs => "unsupported_os",
        }
    }

    pub fn from_code(code: &str) -> Option<RefreshError> {
        ALL.into_iter().find(|e| e.code() == code)
    }

    pub fn of_one_login(self) -> bool {
        !matches!(
            self,
            RefreshError::NoAgy
                | RefreshError::AgyTooOld
                | RefreshError::NotIsolated
                | RefreshError::UnsupportedOs
                | RefreshError::Cancelled
        )
    }
}

pub const ALL: [RefreshError; 21] = [
    RefreshError::NoAgy,
    RefreshError::AgyTooOld,
    RefreshError::SignIn,
    RefreshError::NotEligible,
    RefreshError::ApiKey,
    RefreshError::Network,
    RefreshError::Timeout,
    RefreshError::TurnStarted,
    RefreshError::WrongAccount,
    RefreshError::LiveChanged,
    RefreshError::InUse,
    RefreshError::Busy,
    RefreshError::Cooldown,
    RefreshError::BadOutput,
    RefreshError::Active,
    RefreshError::NoAccount,
    RefreshError::Cancelled,
    RefreshError::Failed,
    RefreshError::NotIsolated,
    RefreshError::NoLiveLogin,
    RefreshError::UnsupportedOs,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Subcommand,
    Print,
}

impl Form {
    pub fn name(self) -> &'static str {
        match self {
            Form::Subcommand => "usage",
            Form::Print => "print",
        }
    }

    pub fn args(self, log_file: &str) -> Vec<String> {
        let words: Vec<&str> = match self {
            Form::Subcommand => vec!["usage", "--output-format", "json"],
            Form::Print => vec![
                "-p",
                "/usage",
                "--output-format",
                "json",
                "--print-timeout",
                "60s",
                "--sandbox",
                "--log-file",
                log_file,
            ],
        };
        words.into_iter().map(str::to_string).collect()
    }
}

pub fn parse_version(text: &str) -> Option<(u32, u32, u32)> {
    text.split_whitespace().find_map(|word| {
        let word = word.trim_start_matches('v');
        let mut parts = word.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch: String = parts
            .next()?
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        Some((major, minor, patch.parse().ok()?))
    })
}

pub fn form_for(version: (u32, u32, u32)) -> Result<Form, RefreshError> {
    if version < OLDEST {
        Err(RefreshError::AgyTooOld)
    } else if version >= SUBCOMMAND_FROM {
        Ok(Form::Subcommand)
    } else {
        Ok(Form::Print)
    }
}

const SIGN_IN: [&str; 9] = [
    "not logged in",
    "not signed in",
    "unauthenticated",
    "authentication required",
    "authentication failed",
    "login required",
    "please log in",
    "please sign in",
    "sign in required",
];

const MISSING_LOGIN: [&str; 6] = [
    "not logged in",
    "not signed in",
    "login required",
    "please log in",
    "please sign in",
    "sign in required",
];

const NOT_ELIGIBLE: [&str; 9] = [
    "not eligible",
    "ineligible",
    "not available for",
    "not enabled for",
    "does not have access",
    "do not have access",
    "doesn't have access",
    "no access to this",
    "no access to usage",
];

const NETWORK_WORDS: [&str; 8] = [
    "network",
    "offline",
    "dns",
    "tls",
    "proxy",
    "unreachable",
    "econnrefused",
    "econnreset",
];

const NETWORK_PHRASES: [&str; 5] = [
    "connection refused",
    "connection reset",
    "no such host",
    "dial tcp",
    "i/o timeout",
];

fn has_word(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

fn agy_error_fields(stderr: &str) -> Option<String> {
    let line = stderr
        .lines()
        .find_map(|l| l.trim_start().strip_prefix("AGY_ERROR:"))?;
    let json: Value = serde_json::from_str(line.trim()).ok()?;
    let part = |key: &str| json.get(key).and_then(Value::as_str).unwrap_or_default();
    Some(format!("{} {}", part("status"), part("code")))
}

fn stdout_words(root: Option<&Value>) -> String {
    let Some(root) = root else {
        return String::new();
    };
    let part = |key: &str| root.get(key).and_then(Value::as_str).unwrap_or_default();
    format!("{} {}", part("error"), part("status"))
}

fn failure_text(stderr: &str, stdout: Option<&Value>) -> String {
    let mut text = match agy_error_fields(stderr) {
        Some(fields) => fields,
        None => stderr.chars().take(4096).collect(),
    };
    text.push(' ');
    text.push_str(&stdout_words(stdout));
    text.to_lowercase()
}

pub fn names_missing_login(stderr: &str, stdout: &[u8]) -> bool {
    let root: Option<Value> = serde_json::from_slice(stdout).ok().filter(Value::is_object);
    let text = failure_text(stderr, root.as_ref());
    MISSING_LOGIN.iter().any(|m| text.contains(m))
}

pub fn classify_failure(exit: Option<i32>, stderr: &str, stdout: Option<&Value>) -> RefreshError {
    if exit == Some(2) {
        return RefreshError::ApiKey;
    }
    let text = failure_text(stderr, stdout);
    if SIGN_IN.iter().any(|m| text.contains(m)) {
        return RefreshError::SignIn;
    }
    if names_not_eligible(&text) {
        return RefreshError::NotEligible;
    }
    if names_network(&text) {
        return RefreshError::Network;
    }
    RefreshError::BadOutput
}

fn names_not_eligible(text: &str) -> bool {
    NOT_ELIGIBLE.iter().any(|m| has_word(text, m))
}

fn names_network(text: &str) -> bool {
    NETWORK_WORDS.iter().any(|w| has_word(text, w))
        || NETWORK_PHRASES.iter().any(|p| text.contains(p))
}

fn names_a_failure(lower: &str) -> bool {
    SIGN_IN.iter().any(|m| lower.contains(m)) || names_not_eligible(lower) || names_network(lower)
}

const DETAIL_CAP: usize = 160;
const DETAIL_SCAN: usize = 4096;

pub fn sanitize_detail(line: &str) -> String {
    static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)+").expect("email")
    });
    static PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(^|[\s'"(=:\[])(?:~|[A-Za-z]:)?[/\\][^\s'",;)\]]*"#).expect("path")
    });
    static LONG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[A-Za-z0-9_\-./+=]{20,}").expect("long"));
    let scanned: String = line.chars().take(DETAIL_SCAN).collect();
    let text = EMAIL.replace_all(&scanned, "<email>");
    let text = PATH.replace_all(&text, "${1}<path>");
    let text = LONG.replace_all(&text, "<redacted>");
    text.trim().chars().take(DETAIL_CAP).collect()
}

pub fn failure_detail(stderr: &str, stdout: &[u8]) -> Option<String> {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let picked = lines
        .iter()
        .find(|l| names_a_failure(&l.to_lowercase()))
        .or(lines.first())
        .map(|l| l.to_string())
        .or_else(|| {
            let root: Value = serde_json::from_slice(stdout).ok()?;
            let error = root.get("error").and_then(Value::as_str)?.trim();
            (!error.is_empty()).then(|| error.to_string())
        })?;
    let detail = sanitize_detail(&picked);
    (!detail.is_empty()).then_some(detail)
}

fn number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

pub fn tripwire(root: &Value) -> bool {
    if number(root.get("num_turns")).is_some_and(|n| n != 0.0) {
        return true;
    }
    if root
        .get("conversation_id")
        .and_then(Value::as_str)
        .is_some_and(|c| !c.is_empty())
    {
        return true;
    }
    let Some(usage) = root.get("usage").filter(|u| u.is_object()) else {
        return false;
    };
    if let Some(total) = number(usage.get("total_tokens")) {
        return total != 0.0;
    }
    [
        "input_tokens",
        "output_tokens",
        "thinking_tokens",
        "cache_read_tokens",
    ]
    .iter()
    .any(|k| number(usage.get(*k)).is_some_and(|n| n != 0.0))
}

fn text_of<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| value.get(*k).and_then(Value::as_str))
        .filter(|s| !s.is_empty())
}

fn bar(bucket: &Value) -> Option<(String, UsageWindow)> {
    if bucket.get("disabled").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let reset = bucket.get("reset_time").and_then(Value::as_str);
    let remaining = match bucket.get("remaining_fraction").and_then(Value::as_f64) {
        Some(fraction) => fraction,
        None if bucket.get("remaining_amount").is_none() && reset.is_some() => 0.0,
        None => return None,
    };
    let label = if bucket.get("window").and_then(Value::as_str) == Some("weekly") {
        "Week"
    } else {
        "5h"
    };
    Some((
        label.to_string(),
        UsageWindow {
            projected: false,
            percent: ((1.0 - remaining) * 100.0).clamp(0.0, 100.0),
            resets_at: reset.and_then(parse_iso_ms).map(|ms| ms as f64 / 1000.0),
        },
    ))
}

pub fn parse_cli_usage(root: &Value, now: f64) -> Result<GroupedUsage, RefreshError> {
    if root.get("status").and_then(Value::as_str) != Some("SUCCESS") {
        return Err(RefreshError::BadOutput);
    }
    let command = root.get("command").ok_or(RefreshError::BadOutput)?;
    if command.get("name").and_then(Value::as_str) != Some("usage") {
        return Err(RefreshError::BadOutput);
    }
    let groups = command
        .pointer("/data/groups")
        .and_then(Value::as_array)
        .ok_or(RefreshError::BadOutput)?;
    let out: Vec<GroupedGroup> = groups
        .iter()
        .filter_map(|group| {
            let name = text_of(group, &["display_name", "name"])?.to_string();
            let bars: Vec<_> = group
                .get("buckets")?
                .as_array()?
                .iter()
                .filter_map(bar)
                .collect();
            (!bars.is_empty()).then_some(GroupedGroup { name, bars })
        })
        .collect();
    if out.is_empty() {
        return Err(RefreshError::BadOutput);
    }
    Ok(GroupedUsage {
        groups: out,
        fetched: now,
        source: Some(SOURCE.to_string()),
    })
}

pub fn interpret(
    exit: Option<i32>,
    stdout: &[u8],
    stderr: &str,
    now: f64,
) -> Result<GroupedUsage, RefreshError> {
    let root: Option<Value> = serde_json::from_slice(stdout).ok();
    if exit == Some(2) {
        return Err(RefreshError::ApiKey);
    }
    let Some(root) = root.filter(Value::is_object) else {
        return Err(match exit {
            Some(0) => RefreshError::BadOutput,
            _ => classify_failure(exit, stderr, None),
        });
    };
    if tripwire(&root) {
        return Err(RefreshError::TurnStarted);
    }
    if exit != Some(0) || root.get("status").and_then(Value::as_str) != Some("SUCCESS") {
        return Err(classify_failure(exit, stderr, Some(&root)));
    }
    parse_cli_usage(&root, now)
}

#[cfg(test)]
#[path = "cli_usage_tests.rs"]
mod tests;
