use super::{ClaudeRoot, SessionMeta, SessionTool};
use crate::pages::clock::days_from_civil;
use crate::search::codex_id;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug)]
pub(crate) struct Candidate {
    pub meta: SessionMeta,
    pub tool: SessionTool,
}

fn stat(path: &Path) -> Option<(f64, i64)> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs_f64();
    Some((modified, i64::try_from(meta.len()).unwrap_or(i64::MAX)))
}

pub(crate) fn claude(roots: &[ClaudeRoot], now: f64, window: Option<f64>) -> Vec<Candidate> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut out: HashMap<String, Candidate> = HashMap::new();
    for root in roots {
        let Ok(folders) = fs::read_dir(&root.projects) else {
            continue;
        };
        for folder in folders.flatten() {
            let Ok(files) = fs::read_dir(folder.path()) else {
                continue;
            };
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                let Some(id) = name.strip_suffix(".jsonl") else {
                    continue;
                };
                let path = file.path();
                let Some((modified, size)) = stat(&path) else {
                    continue;
                };
                if window.is_some_and(|w| now - modified >= w) {
                    continue;
                }
                let real = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
                if !seen.insert(real) {
                    continue;
                }
                let key = format!("claude:{id}");
                if out.get(&key).is_some_and(|c| c.meta.modified >= modified) {
                    continue;
                }
                out.insert(
                    key.clone(),
                    Candidate {
                        meta: SessionMeta {
                            key,
                            tool_key: SessionTool::Claude.key().into(),
                            session_id: id.to_string(),
                            title: String::new(),
                            folder: String::new(),
                            path: path.to_string_lossy().into_owned(),
                            config_dir: root.config_dir.clone(),
                            modified,
                            size,
                            parent: None,
                            account: None,
                            started: None,
                        },
                        tool: SessionTool::Claude,
                    },
                );
            }
        }
    }
    out.into_values().collect()
}

fn number(name: &std::ffi::OsStr) -> Option<i64> {
    let s = name.to_str()?;
    (!s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn sub_dirs(dir: &Path) -> Vec<(i64, PathBuf)> {
    fs::read_dir(dir)
        .map(|read| {
            read.flatten()
                .filter_map(|e| Some((number(&e.file_name())?, e.path())))
                .collect()
        })
        .unwrap_or_default()
}

fn dated_files(root: &Path, now: f64, window: Option<f64>) -> Vec<(String, PathBuf)> {
    let oldest_day = window.map(|w| ((now - w) / 86_400.0).floor() as i64 - 1);
    let mut out = Vec::new();
    for (year, year_dir) in sub_dirs(root) {
        for (month, month_dir) in sub_dirs(&year_dir) {
            if !(1..=12).contains(&month) {
                continue;
            }
            for (day, day_dir) in sub_dirs(&month_dir) {
                if !(1..=31).contains(&day)
                    || oldest_day.is_some_and(|oldest| days_from_civil(year, month, day) < oldest)
                {
                    continue;
                }
                let Ok(files) = fs::read_dir(&day_dir) else {
                    continue;
                };
                for file in files.flatten() {
                    out.push((file.file_name().to_string_lossy().into_owned(), file.path()));
                }
            }
        }
    }
    out
}

pub(crate) fn codex(sessions: &Path, now: f64, window: Option<f64>) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (name, path) in dated_files(sessions, now, window) {
        if !name.starts_with("rollout-") || !name.ends_with(".jsonl") {
            continue;
        }
        let Some((modified, size)) = stat(&path) else {
            continue;
        };
        if window.is_some_and(|w| now - modified >= w) {
            continue;
        }
        let id = codex_id(&name);
        out.push(Candidate {
            meta: SessionMeta {
                key: format!("codex:{id}"),
                tool_key: SessionTool::Codex.key().into(),
                session_id: id,
                title: String::new(),
                folder: String::new(),
                path: path.to_string_lossy().into_owned(),
                config_dir: None,
                modified,
                size,
                parent: None,
                account: None,
                started: None,
            },
            tool: SessionTool::Codex,
        });
    }
    out
}

pub(crate) fn notchling(sessions: &Path, now: f64, window: Option<f64>) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (name, path) in dated_files(sessions, now, window) {
        let Some(id) = name.strip_suffix(".jsonl") else {
            continue;
        };
        let Some((modified, size)) = stat(&path) else {
            continue;
        };
        if window.is_some_and(|w| now - modified >= w) {
            continue;
        }
        out.push(Candidate {
            meta: SessionMeta {
                key: format!("notchling:{id}"),
                tool_key: SessionTool::Notchling.key().into(),
                session_id: id.to_string(),
                title: String::new(),
                folder: String::new(),
                path: path.to_string_lossy().into_owned(),
                config_dir: None,
                modified,
                size,
                parent: None,
                account: None,
                started: None,
            },
            tool: SessionTool::Notchling,
        });
    }
    out
}
