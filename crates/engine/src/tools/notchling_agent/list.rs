use super::lease;
use crate::sessions::own_runs::is_own_run;
use crate::sessions::{Agent, AgentGroup, AgentTarget};
use crate::tools::codex::list::{days_from_civil, numbered_dirs};
use crate::transcript::agent::{self, State};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub const ENV: &str = "NOTCHLING_AGENT_HOME";
pub const MAX_SCANNED: usize = 1_000;
pub const HOST: &str = "Notchling Agent";
pub const ROW_PREFIX: &str = "notchling:";

pub fn home(data_dir: &Path, env: Option<&OsStr>) -> PathBuf {
    match env.filter(|v| !v.is_empty()) {
        Some(custom) => PathBuf::from(custom),
        None => data_dir.join("agent"),
    }
}

pub fn sessions_dir(home: &Path) -> PathBuf {
    home.join("sessions")
}

fn modified_ms(path: &Path) -> i64 {
    std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as i64)
}

fn is_session_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == "jsonl")
        && path
            .file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| !s.is_empty())
}

pub fn files(home: &Path, within_days: Option<i64>, now_ms: i64, limit: usize) -> Vec<PathBuf> {
    let today = now_ms.div_euclid(86_400_000);
    let mut out: Vec<PathBuf> = Vec::new();
    let mut scanned = 0;
    'years: for (year, year_dir) in numbered_dirs(&sessions_dir(home), 4) {
        for (month, month_dir) in numbered_dirs(&year_dir, 2) {
            for (day, day_dir) in numbered_dirs(&month_dir, 2) {
                if let Some(days) = within_days {
                    if today - days_from_civil(i64::from(year), month, day) > days {
                        continue;
                    }
                }
                let Ok(entries) = std::fs::read_dir(&day_dir) else {
                    continue;
                };
                let mut found: Vec<(i64, PathBuf)> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| is_session_file(p))
                    .map(|p| (modified_ms(&p), p))
                    .collect();
                found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
                found.truncate(MAX_SCANNED - scanned);
                scanned += found.len();
                out.extend(found.into_iter().map(|(_, p)| p));
                if out.len() >= limit || scanned >= MAX_SCANNED {
                    break 'years;
                }
            }
        }
    }
    out.truncate(limit);
    out
}

pub fn find(home: &Path, id: &str) -> Option<PathBuf> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let wanted = format!("{id}.jsonl");
    for (_, year) in numbered_dirs(&sessions_dir(home), 4) {
        for (_, month) in numbered_dirs(&year, 2) {
            for (_, day) in numbered_dirs(&month, 2) {
                let path = day.join(&wanted);
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}

fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

pub const KEYLESS_ENDPOINT: &str = "local";

pub fn account_of(meta: &agent::Meta) -> Option<String> {
    let named = meta.endpoint.trim();
    let host = meta.host.trim();
    let endpoint = if (named.is_empty() || named == KEYLESS_ENDPOINT) && !host.is_empty() {
        host
    } else {
        named
    };
    let model = meta.model.trim();
    match (endpoint.is_empty(), model.is_empty()) {
        (true, true) => None,
        (true, false) => Some(model.to_owned()),
        (false, true) => Some(endpoint.to_owned()),
        (false, false) => Some(format!("{endpoint} \u{b7} {model}")),
    }
}

pub fn account_line(transcript_path: &str) -> Option<String> {
    account_of(&agent::meta(transcript_path)?)
}

pub fn session(
    home: &Path,
    path: &Path,
    now_ms: i64,
    is_alive: &dyn Fn(u32) -> bool,
) -> Option<Agent> {
    let text = path.to_string_lossy().into_owned();
    let meta = agent::meta(&text)?;
    if meta.parent.is_some() || is_own_run(&meta.cwd) {
        return None;
    }
    let tail = agent::tail(&text);
    let modified = modified_ms(path);
    let held = lease::held(home, &meta.id, modified, now_ms, is_alive);
    let (group, label) = match agent::state(&tail, held) {
        State::Working => (AgentGroup::Working, "Working"),
        State::NeedsYou => (AgentGroup::NeedsInput, "Needs input"),
        State::Stopped => (AgentGroup::Completed, "Stopped"),
        State::Idle => (AgentGroup::Completed, "Idle"),
    };
    let detail = match (group, &tail.waiting) {
        (AgentGroup::NeedsInput, Some(tool)) if !tool.is_empty() => {
            Some(format!("{tool} needs your OK"))
        }
        _ => None,
    };
    let name = tail
        .title
        .clone()
        .or_else(|| meta.first_prompt.clone())
        .unwrap_or_else(|| format!("{HOST} {}", short_id(&meta.id)));
    let mut agent = finished(&meta.id, &name, &meta.cwd, Some(text), modified);
    agent.group = group;
    agent.label = label.to_owned();
    agent.detail = detail;
    Some(agent)
}

pub fn finished(
    id: &str,
    name: &str,
    cwd: &str,
    transcript: Option<String>,
    since_ms: i64,
) -> Agent {
    Agent {
        id: format!("{ROW_PREFIX}{id}"),
        name: name.to_owned(),
        project: cwd.rsplit('/').next().unwrap_or("").to_owned(),
        group: AgentGroup::Completed,
        label: "Idle".to_owned(),
        detail: None,
        since_ms,
        target: AgentTarget::Resume {
            session_id: id.to_owned(),
            cwd: cwd.to_owned(),
        },
        cwd: cwd.to_owned(),
        suggested_reply: None,
        transcript_path: transcript,
        host: HOST.to_owned(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
        blocker: None,
    }
}

pub fn sessions(
    home: &Path,
    within_days: Option<i64>,
    now_ms: i64,
    limit: usize,
    is_alive: &dyn Fn(u32) -> bool,
) -> Vec<Agent> {
    files(home, within_days, now_ms, limit.saturating_mul(2))
        .iter()
        .filter_map(|path| session(home, path, now_ms, is_alive))
        .take(limit)
        .collect()
}
