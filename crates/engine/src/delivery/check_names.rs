use super::config::Config;
use super::train::gates::CHECK as GATE_CHECK;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

pub const MAX_FILES: usize = 200;
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
pub const PR: &str = "checks.pr";
pub const TRAIN: &str = "checks.train";
pub const REPRO: &str = "bugRepro.check";
pub const DELIVERY_FILE: &str = ".notchling/delivery.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    pub id: String,
    pub name: Option<String>,
    pub matrix: bool,
    pub uses: bool,
}

impl Job {
    pub fn shown(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workflow {
    pub file: String,
    pub events: Vec<String>,
    pub filters: Vec<Filter>,
    pub jobs: Vec<Job>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    pub event: String,
    pub key: String,
    pub values: Vec<String>,
}

const FILTERS: [&str; 5] = [
    "paths",
    "paths-ignore",
    "branches",
    "branches-ignore",
    "types",
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unsure {
    pub name: String,
    pub field: &'static str,
    pub from: Origin,
    #[serde(flatten)]
    pub why: Unverifiable,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub unknown: Vec<Unknown>,
    pub unsure: Vec<Unsure>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Delivery,
    Checks,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unknown {
    pub name: String,
    pub field: &'static str,
    pub from: Origin,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Unverifiable {
    NoCheckout,
    ConfigUnreadable,
    WorkflowsUnreadable,
    WorkflowUnparsable { file: String },
    NotDefaultBranch { branch: String, default: String },
    LocalChanges { file: String },
    GitFailed,
    NoRemoteBranch { default: String },
    NotPushed { default: String },
    FilteredTrigger { file: String, filter: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Checked(Found),
    Unverifiable(Unverifiable),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scan {
    Read(Vec<Workflow>),
    Unreadable,
    Unparsable(String),
}

type Line<'a> = (usize, &'a str);

fn indent(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn key_of(body: &str) -> Option<(String, &str)> {
    if body.starts_with('-') {
        return None;
    }
    for quote in ['"', '\''] {
        if let Some(rest) = body.strip_prefix(quote) {
            let end = rest.find(quote)?;
            let after = rest[end + 1..].strip_prefix(':')?;
            return Some((rest[..end].to_string(), after));
        }
    }
    match body.split_once(": ") {
        Some((key, rest)) => Some((key.trim().to_string(), rest)),
        None => body
            .split_once(" #")
            .map_or(body, |(head, _)| head)
            .trim_end()
            .strip_suffix(':')
            .map(|key| (key.trim().to_string(), "")),
    }
}

fn scalar(text: &str) -> Result<String, ()> {
    let text = text.trim();
    if text.is_empty() || text.starts_with('#') {
        return Ok(String::new());
    }
    if text.starts_with(['|', '>', '{', '[', '&', '*', '!']) {
        return Err(());
    }
    let ends_clean = |after: &str| {
        let after = after.trim();
        after.is_empty() || after.starts_with('#')
    };
    if let Some(rest) = text.strip_prefix('"') {
        let end = rest.find('"').ok_or(())?;
        let inner = &rest[..end];
        if inner.contains('\\') || !ends_clean(&rest[end + 1..]) {
            return Err(());
        }
        return Ok(inner.to_string());
    }
    if let Some(rest) = text.strip_prefix('\'') {
        let end = rest.find('\'').ok_or(())?;
        let after = &rest[end + 1..];
        if after.starts_with('\'') || !ends_clean(after) {
            return Err(());
        }
        return Ok(rest[..end].to_string());
    }
    Ok(text
        .split_once(" #")
        .map_or(text, |(head, _)| head)
        .trim_end()
        .to_string())
}

type Triggers = (Vec<String>, Vec<Filter>);

fn list_values(value: &str) -> Option<Vec<String>> {
    let text = value.trim();
    if let Some(inner) = text.strip_prefix('[') {
        let inner = inner.split_once(']')?.0;
        return inner
            .split(',')
            .filter(|item| !item.trim().is_empty())
            .map(|item| scalar(item).ok())
            .collect();
    }
    let single = scalar(text).ok()?;
    Some(if single.is_empty() {
        Vec::new()
    } else {
        vec![single]
    })
}

fn parse_on(rest: &str, block: &[Line<'_>]) -> Option<Triggers> {
    let text = rest.trim();
    if let Some(inner) = text.strip_prefix('[') {
        let inner = inner.split_once(']')?.0;
        let events = inner
            .split(',')
            .map(|item| scalar(item).ok().filter(|s| !s.is_empty()))
            .collect::<Option<Vec<String>>>()?;
        return Some((events, Vec::new()));
    }
    let single = scalar(text).ok()?;
    if !single.is_empty() {
        return Some((vec![single], Vec::new()));
    }
    let first = block.first()?.0;
    let mut events: Vec<String> = Vec::new();
    let mut filters: Vec<Filter> = Vec::new();
    let mut inner_at: Option<usize> = None;
    let mut open: Option<usize> = None;
    for (at, body) in block {
        if *at == first {
            inner_at = None;
            open = None;
            if let Some(item) = body.strip_prefix("- ") {
                events.push(scalar(item).ok()?);
            } else {
                let (event, value) = key_of(body)?;
                if !scalar(&value).ok()?.is_empty() {
                    return None;
                }
                events.push(event);
            }
            continue;
        }
        let inner = *inner_at.get_or_insert(*at);
        if let Some(item) = body.strip_prefix("- ") {
            if let Some(i) = open {
                filters[i].values.push(scalar(item).ok()?);
            }
            continue;
        }
        if *at != inner {
            continue;
        }
        open = None;
        let (Some(event), Some((key, value))) = (events.last(), key_of(body)) else {
            continue;
        };
        if FILTERS.contains(&key.as_str()) {
            filters.push(Filter {
                event: event.clone(),
                key,
                values: list_values(value)?,
            });
            if value.trim().is_empty() || value.trim().starts_with('#') {
                open = Some(filters.len() - 1);
            }
        }
    }
    Some((events, filters))
}

fn parse_jobs(rest: &str, block: &[Line<'_>]) -> Option<Vec<Job>> {
    if !scalar(rest).ok()?.is_empty() {
        return None;
    }
    let mut jobs: Vec<Job> = Vec::new();
    let Some(job_at) = block.first().map(|line| line.0) else {
        return Some(jobs);
    };
    let mut field_at: Option<usize> = None;
    let mut in_strategy = false;
    for (at, body) in block {
        if *at < job_at {
            return None;
        }
        if *at == job_at {
            let (id, value) = key_of(body)?;
            if !scalar(value).ok()?.is_empty() {
                return None;
            }
            jobs.push(Job {
                id,
                name: None,
                matrix: false,
                uses: false,
            });
            field_at = None;
            in_strategy = false;
            continue;
        }
        let job = jobs.last_mut()?;
        let fields = *field_at.get_or_insert(*at);
        let Some((key, value)) = key_of(body) else {
            continue;
        };
        if *at == fields {
            in_strategy = key == "strategy";
            match key.as_str() {
                "name" => {
                    let name = scalar(value).ok().filter(|name| !name.is_empty())?;
                    job.name = Some(name);
                }
                "uses" => job.uses = true,
                "strategy" => job.matrix |= scalar(value).ok()?.contains("${{"),
                _ => {}
            }
        } else if in_strategy && key == "matrix" {
            job.matrix = true;
        }
    }
    Some(jobs)
}

pub fn parse(file: &str, text: &str) -> Result<Workflow, String> {
    let lines: Vec<Line<'_>> = text
        .lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .filter_map(|line| {
            let body = line.trim();
            (!body.is_empty() && !body.starts_with('#')).then(|| (indent(line), body))
        })
        .collect();
    let mut events = Vec::new();
    let mut filters = Vec::new();
    let mut jobs = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let (at, body) = lines[i];
        let end = lines[i + 1..]
            .iter()
            .position(|line| line.0 == 0)
            .map_or(lines.len(), |p| i + 1 + p);
        if at == 0 {
            if let Some((key, rest)) = key_of(body) {
                let block = &lines[i + 1..end];
                match key.as_str() {
                    "on" | "true" => {
                        (events, filters) =
                            parse_on(rest, block).ok_or_else(|| file.to_string())?;
                    }
                    "jobs" => jobs = parse_jobs(rest, block).ok_or_else(|| file.to_string())?,
                    _ => {}
                }
            }
        }
        i = end;
    }
    Ok(Workflow {
        file: file.to_string(),
        events,
        filters,
        jobs,
    })
}

pub fn reports(job: &Job, wanted: &str) -> bool {
    let shown = job.shown();
    if let Some(at) = shown.find("${{") {
        let prefix = &shown[..at];
        let suffix = shown
            .rfind("}}")
            .filter(|end| *end > at)
            .map_or("", |end| &shown[end + 2..]);
        if prefix.trim().is_empty() && suffix.trim().is_empty() {
            return false;
        }
        return wanted.len() > prefix.len() + suffix.len()
            && wanted.starts_with(prefix)
            && wanted.ends_with(suffix);
    }
    let rest = wanted.strip_prefix(shown);
    if job.uses {
        return rest.is_some_and(|rest| rest.len() > 3 && rest.starts_with(" / "));
    }
    if job.matrix {
        return rest.is_some_and(|rest| rest.starts_with(" (") && rest.ends_with(')'));
    }
    wanted == shown
}

fn fires(events: &[String], field: &str) -> bool {
    let wanted: &[&str] = if field == TRAIN {
        &["merge_group", "pull_request"]
    } else {
        &["pull_request", "pull_request_target"]
    };
    events.iter().any(|event| wanted.contains(&event.as_str()))
}

fn workflow_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext == "yml" || ext == "yaml")
}

fn folder_of(root: &Path) -> PathBuf {
    root.join(".github").join("workflows")
}

fn listed(root: &Path) -> Result<Vec<PathBuf>, Scan> {
    let entries = match std::fs::read_dir(folder_of(root)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(Scan::Read(Vec::new()))
        }
        Err(_) => return Err(Scan::Unreadable),
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| workflow_file(path))
        .collect();
    paths.sort();
    paths.truncate(MAX_FILES);
    Ok(paths)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn scan(root: &Path) -> Scan {
    let paths = match listed(root) {
        Ok(paths) => paths,
        Err(scan) => return scan,
    };
    let mut workflows = Vec::new();
    for path in paths {
        let file = format!(".github/workflows/{}", file_name(&path));
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            return Scan::Unparsable(file);
        };
        if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
            return Scan::Unparsable(file);
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Scan::Unparsable(file);
        };
        match parse(&file, &text) {
            Ok(workflow) => workflows.push(workflow),
            Err(file) => return Scan::Unparsable(file),
        }
    }
    Scan::Read(workflows)
}

fn nanos(time: std::io::Result<SystemTime>) -> u128 {
    time.ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

type Stamp = Vec<(String, u64, u128)>;

fn stamp(root: &Path) -> Result<Stamp, Scan> {
    let folder = std::fs::symlink_metadata(folder_of(root)).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            Scan::Read(Vec::new())
        } else {
            Scan::Unreadable
        }
    })?;
    let mut out = vec![(String::new(), folder.len(), nanos(folder.modified()))];
    for path in listed(root)? {
        let meta = std::fs::symlink_metadata(&path).ok();
        out.push((
            file_name(&path),
            meta.as_ref().map_or(0, |m| m.len()),
            meta.map_or(0, |m| nanos(m.modified())),
        ));
    }
    Ok(out)
}

#[derive(Default)]
pub struct Cache {
    kept: Mutex<HashMap<PathBuf, (Stamp, Scan)>>,
}

impl Cache {
    pub fn new() -> Cache {
        Cache::default()
    }

    pub fn scan(&self, root: &Path) -> Scan {
        let now = match stamp(root) {
            Ok(now) => now,
            Err(scan) => return scan,
        };
        {
            let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((was, scan)) = kept.get(root) {
                if *was == now {
                    return scan.clone();
                }
            }
        }
        let fresh = scan(root);
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        kept.insert(root.to_path_buf(), (now, fresh.clone()));
        fresh
    }
}

pub fn glob(pattern: &str, text: &str) -> bool {
    fn at(p: &[char], t: &[char]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some('*') if p.get(1) == Some(&'*') => (0..=t.len()).any(|i| at(&p[2..], &t[i..])),
            Some('*') => {
                let stop = t.iter().position(|c| *c == '/').unwrap_or(t.len());
                (0..=stop).any(|i| at(&p[1..], &t[i..]))
            }
            Some('?') => t.first().is_some_and(|c| *c != '/') && at(&p[1..], &t[1..]),
            Some(c) => t.first() == Some(c) && at(&p[1..], &t[1..]),
        }
    }
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    at(&p, &t)
}

fn plain_pattern(pattern: &str) -> bool {
    !pattern.starts_with('!') && !pattern.contains(['[', ']', '+', '?', '\\'])
}

pub fn skips(filter: &Filter, default: &str) -> bool {
    let values = &filter.values;
    match filter.key.as_str() {
        "branches" => {
            !values.iter().all(|p| plain_pattern(p)) || !values.iter().any(|p| glob(p, default))
        }
        "branches-ignore" => values.iter().any(|p| !plain_pattern(p) || glob(p, default)),
        "types" => {
            let needed: &[&str] = if filter.event == "merge_group" {
                &["checks_requested"]
            } else {
                &["opened", "synchronize", "reopened"]
            };
            !needed.iter().all(|n| values.iter().any(|v| v == n))
        }
        _ => true,
    }
}

fn reported(
    workflows: &[Workflow],
    field: &str,
    name: &str,
    default: &str,
) -> Result<bool, Unverifiable> {
    let mut filtered = None;
    for workflow in workflows {
        if !workflow.jobs.iter().any(|job| reports(job, name)) {
            continue;
        }
        let firing: Vec<&String> = workflow
            .events
            .iter()
            .filter(|event| fires(std::slice::from_ref(*event), field))
            .collect();
        let filter_of = |event: &String| {
            workflow
                .filters
                .iter()
                .find(|filter| &filter.event == event && skips(filter, default))
                .map(|filter| filter.key.clone())
        };
        if firing.iter().any(|event| filter_of(event).is_none()) {
            return Ok(true);
        }
        if filtered.is_none() {
            filtered = firing.iter().find_map(|event| {
                filter_of(event).map(|filter| Unverifiable::FilteredTrigger {
                    file: workflow.file.clone(),
                    filter,
                })
            });
        }
    }
    filtered.map_or(Ok(false), Err)
}

pub fn unknown(
    config: &Config,
    workflows: &[Workflow],
    checks_pr: &[String],
    checks_train: &[String],
    default: &str,
) -> Found {
    let fields: [(&'static str, &[String], &[String]); 3] = [
        (PR, config.checks.pr.as_slice(), checks_pr),
        (TRAIN, config.checks.train.as_slice(), checks_train),
        (REPRO, std::slice::from_ref(&config.bug_repro.check), &[]),
    ];
    let mut out = Found::default();
    for (field, own, sets) in fields {
        let mut seen: Vec<&String> = Vec::new();
        for name in own.iter().chain(sets.iter()) {
            if seen.contains(&name) {
                continue;
            }
            seen.push(name);
            if name.as_str() == GATE_CHECK {
                continue;
            }
            let result = reported(workflows, field, name, default);
            if result == Ok(true) {
                continue;
            }
            for (list, from) in [(own, Origin::Delivery), (sets, Origin::Checks)] {
                if !list.contains(name) {
                    continue;
                }
                match &result {
                    Err(why) => out.unsure.push(Unsure {
                        name: name.clone(),
                        field,
                        from,
                        why: why.clone(),
                    }),
                    _ => out.unknown.push(Unknown {
                        name: name.clone(),
                        field,
                        from,
                    }),
                }
            }
        }
    }
    out
}
