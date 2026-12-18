use super::config::Config;
use super::train::gates::CHECK as GATE_CHECK;
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const MAX_FILES: usize = 200;
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
pub const PR: &str = "checks.pr";
pub const TRAIN: &str = "checks.train";
pub const REPRO: &str = "bugRepro.check";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    pub name: Option<String>,
}

impl Job {
    pub fn shown(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unknown {
    pub name: String,
    pub field: &'static str,
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn content(line: &str) -> Option<&str> {
    let body = line.trim();
    (!body.is_empty() && !body.starts_with('#')).then_some(body)
}

fn key_of(body: &str) -> Option<(&str, &str)> {
    if body.starts_with('-') {
        return None;
    }
    match body.split_once(": ") {
        Some((key, rest)) => Some((key.trim(), rest)),
        None => body
            .split_once(" #")
            .map_or(body, |(head, _)| head)
            .trim_end()
            .strip_suffix(':')
            .map(|key| (key.trim(), "")),
    }
}

fn value(text: &str) -> &str {
    let text = text.trim();
    if text.starts_with('#') {
        return "";
    }
    for quote in ['"', '\''] {
        if let Some(rest) = text.strip_prefix(quote) {
            return match rest.find(quote) {
                Some(end) => &text[..end + 2],
                None => text,
            };
        }
    }
    text.split_once(" #")
        .map_or(text, |(head, _)| head)
        .trim_end()
}

fn unquote(text: &str) -> &str {
    let text = text.trim();
    for quote in ['"', '\''] {
        if let Some(inner) = text
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner;
        }
    }
    text
}

pub fn jobs_in(text: &str) -> Vec<Job> {
    let mut jobs = Vec::new();
    let mut in_jobs = false;
    let mut job_indent: Option<usize> = None;
    let mut field_indent: Option<usize> = None;
    let mut current: Option<Job> = None;
    for line in text.lines() {
        let Some(body) = content(line) else {
            continue;
        };
        let at = indent(line);
        if at == 0 {
            jobs.extend(current.take());
            in_jobs = key_of(body)
                .is_some_and(|(key, rest)| unquote(key) == "jobs" && value(rest).is_empty());
            job_indent = None;
            continue;
        }
        if !in_jobs {
            continue;
        }
        let jobs_at = *job_indent.get_or_insert(at);
        if at < jobs_at {
            continue;
        }
        if at == jobs_at {
            jobs.extend(current.take());
            field_indent = None;
            current = key_of(body).map(|(key, _)| Job {
                id: unquote(key).to_string(),
                name: None,
            });
            continue;
        }
        let Some(job) = current.as_mut() else {
            continue;
        };
        if at != *field_indent.get_or_insert(at) {
            continue;
        }
        if let Some((key, rest)) = key_of(body) {
            let name = unquote(value(rest));
            if unquote(key) == "name" && !name.is_empty() {
                job.name = Some(name.to_string());
            }
        }
    }
    jobs.extend(current.take());
    jobs
}

pub fn reports(job: &Job, wanted: &str) -> bool {
    let shown = job.shown();
    if let Some(at) = shown.find("${{") {
        let stem = shown[..at].trim_end();
        return !stem.is_empty() && wanted.starts_with(stem);
    }
    wanted == shown
        || wanted
            .strip_prefix(shown)
            .is_some_and(|rest| rest.starts_with(" (") || rest.starts_with(" / "))
}

fn workflow_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext == "yml" || ext == "yaml")
}

pub fn reported_in(root: &Path) -> Option<Vec<Job>> {
    let folder = root.join(".github").join("workflows");
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| workflow_file(path))
        .collect();
    paths.sort();
    let mut jobs = Vec::new();
    for path in paths.into_iter().take(MAX_FILES) {
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(&path) {
            jobs.extend(jobs_in(&text));
        }
    }
    Some(jobs)
}

pub fn unknown(config: &Config, jobs: &[Job]) -> Vec<Unknown> {
    let fields: [(&'static str, &[String]); 3] = [
        (PR, config.checks.pr.as_slice()),
        (TRAIN, config.checks.train.as_slice()),
        (REPRO, std::slice::from_ref(&config.bug_repro.check)),
    ];
    let mut out = Vec::new();
    for (field, names) in fields {
        for name in names {
            let known = name.as_str() == GATE_CHECK || jobs.iter().any(|job| reports(job, name));
            if !known {
                out.push(Unknown {
                    name: name.clone(),
                    field,
                });
            }
        }
    }
    out
}
