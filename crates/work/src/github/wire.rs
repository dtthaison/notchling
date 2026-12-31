use super::model::{
    CheckSummary, Diff, EditHistory, Issue, Pull, PullFile, RunState, TimelineEvent, TimelinePage,
    MAX_DIFF, MAX_FAILING, NAME_CUT,
};
use super::types::{hash_text, Error, Untrusted};
use crate::delivery::train::gates::CHECK as APPROVAL_CHECK;
use serde::Deserialize;

const REF_MAX: usize = 255;
const LABEL_MAX: usize = 100;

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Deserialize)]
struct Label {
    name: String,
}

#[derive(Deserialize)]
struct Branch {
    sha: String,
    #[serde(rename = "ref")]
    name: String,
    #[serde(default)]
    repo: Option<HeadRepo>,
}

#[derive(Deserialize)]
struct HeadRepo {
    full_name: Option<String>,
}

#[derive(Deserialize)]
struct RawPull {
    number: u64,
    title: Option<String>,
    body: Option<String>,
    draft: Option<bool>,
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    merged_at: Option<String>,
    #[serde(default)]
    author_association: Option<String>,
    updated_at: String,
    head: Branch,
    base: Branch,
    user: Option<User>,
    #[serde(default)]
    labels: Vec<Label>,
}

#[derive(Deserialize)]
struct RawRef {
    #[serde(rename = "ref")]
    name: String,
}

#[derive(Deserialize)]
struct RawFile {
    filename: String,
    status: String,
    #[serde(default)]
    additions: u64,
    #[serde(default)]
    deletions: u64,
}

#[derive(Deserialize)]
struct RawIssue {
    number: u64,
    state: String,
    title: Option<String>,
    body: Option<String>,
    updated_at: String,
    #[serde(default)]
    author_association: Option<String>,
    user: Option<User>,
    #[serde(default)]
    labels: Vec<Label>,
    pull_request: Option<serde_json::Value>,
}

#[derive(Deserialize)]
pub(super) struct RawRun {
    #[serde(default)]
    id: u64,
    name: String,
    status: String,
    conclusion: Option<String>,
}

impl RawRun {
    fn state(&self) -> RunState {
        if self.status != "completed" {
            return RunState::Pending;
        }
        match self.conclusion.as_deref() {
            Some("success" | "neutral" | "skipped") => RunState::Passed,
            _ => RunState::Failed,
        }
    }

    fn replaced_in(&self, runs: &[RawRun]) -> bool {
        self.conclusion.as_deref() == Some("cancelled")
            && runs.iter().any(|later| {
                later.id > self.id
                    && later.name == self.name
                    && later.conclusion.as_deref() != Some("skipped")
                    && later.state() != RunState::Failed
            })
    }
}

#[derive(Deserialize)]
pub(super) struct RawRuns {
    total_count: u64,
    #[serde(default)]
    check_runs: Vec<RawRun>,
}

impl RawRuns {
    pub(super) fn add(&mut self, next: RawRuns) {
        self.total_count = self.total_count.max(next.total_count);
        self.check_runs.extend(next.check_runs);
    }
}

fn json<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T, Error> {
    serde_json::from_str(text).map_err(|_| Error::Unreadable("not the expected JSON"))
}

fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn is_sha(text: &str) -> bool {
    matches!(text.len(), 40 | 64)
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn labels(raw: Vec<Label>) -> Vec<String> {
    raw.into_iter().map(|l| cut(&l.name, LABEL_MAX)).collect()
}

fn author(user: Option<User>) -> String {
    user.map(|u| cut(&u.login, 100))
        .unwrap_or_else(|| "ghost".into())
}

fn pull(raw: RawPull) -> Result<Pull, Error> {
    if !is_sha(&raw.head.sha) {
        return Err(Error::Unreadable("head sha"));
    }
    let title = raw.title.unwrap_or_default();
    Ok(Pull {
        number: raw.number,
        head_sha: raw.head.sha,
        head_ref: cut(&raw.head.name, REF_MAX),
        head_repo: raw
            .head
            .repo
            .and_then(|repo| repo.full_name)
            .map(|name| cut(&name, REF_MAX)),
        base_ref: cut(&raw.base.name, REF_MAX),
        author: author(raw.user),
        association: cut(raw.author_association.as_deref().unwrap_or_default(), 30),
        is_draft: raw.draft.unwrap_or(false),
        closed: raw.state.as_deref() == Some("closed"),
        merged: raw.merged_at.is_some(),
        labels: labels(raw.labels),
        updated_at: raw.updated_at,
        title_hash: hash_text(&title),
        title: Untrusted::new(title),
        body: Untrusted::new(raw.body.unwrap_or_default()),
    })
}

fn issue(raw: RawIssue) -> Issue {
    let title = raw.title.unwrap_or_default();
    let body = raw.body.unwrap_or_default();
    Issue {
        number: raw.number,
        is_pull_request: raw.pull_request.is_some(),
        state: cut(&raw.state, 20),
        association: cut(raw.author_association.as_deref().unwrap_or_default(), 30),
        author: author(raw.user),
        labels: labels(raw.labels),
        updated_at: raw.updated_at,
        title_hash: hash_text(&title),
        body_hash: hash_text(&body),
        title: Untrusted::new(title),
        body: Untrusted::new(body),
    }
}

pub fn pulls(text: &str) -> Result<Vec<Pull>, Error> {
    json::<Vec<RawPull>>(text)?.into_iter().map(pull).collect()
}

pub fn branches(text: &str) -> Result<Vec<super::model::Branch>, Error> {
    Ok(json::<Vec<RawRef>>(text)?
        .into_iter()
        .filter_map(|r| r.name.strip_prefix("refs/heads/").map(str::to_string))
        .map(|name| super::model::Branch {
            name: cut(&name, REF_MAX),
        })
        .collect())
}

pub fn one_pull(text: &str) -> Result<Pull, Error> {
    pull(json::<RawPull>(text)?)
}

pub fn files(text: &str) -> Result<Vec<PullFile>, Error> {
    Ok(json::<Vec<RawFile>>(text)?
        .into_iter()
        .map(|f| PullFile {
            path: f.filename,
            status: cut(&f.status, 30),
            additions: f.additions,
            deletions: f.deletions,
        })
        .collect())
}

pub fn one_issue(text: &str) -> Result<Issue, Error> {
    Ok(issue(json::<RawIssue>(text)?))
}

pub fn issues(text: &str) -> Result<Vec<Issue>, Error> {
    Ok(json::<Vec<RawIssue>>(text)?
        .into_iter()
        .filter(|i| i.pull_request.is_none())
        .map(issue)
        .collect())
}

pub fn diff(text: &str) -> Diff {
    diff_within(text, MAX_DIFF)
}

pub fn diff_within(text: &str, limit: usize) -> Diff {
    if text.len() <= limit {
        return Diff {
            text: Untrusted::new(text.into()),
            truncated: false,
        };
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Diff {
        text: Untrusted::new(text[..end].into()),
        truncated: true,
    }
}

pub(super) fn check_page(text: &str) -> Result<RawRuns, Error> {
    json(text)
}

pub(super) fn summary(raw: RawRuns) -> CheckSummary {
    let mut summary = CheckSummary {
        truncated: raw.total_count > raw.check_runs.len() as u64,
        ..CheckSummary::default()
    };
    let runs = raw.check_runs;
    for run in runs.iter().filter(|run| !run.replaced_in(&runs)) {
        let state = run.state();
        let gate = run.name == APPROVAL_CHECK;
        summary.total += 1;
        summary.gate += u64::from(gate);
        match state {
            RunState::Passed => summary.passed += 1,
            RunState::Pending => {
                summary.pending += 1;
                summary.approval_pending += u64::from(gate);
            }
            RunState::Failed => {
                summary.failed += 1;
                if summary.failing.len() < MAX_FAILING {
                    summary.failing.push(cut(&run.name, NAME_CUT));
                }
            }
        }
        summary.runs.push((cut(&run.name, NAME_CUT), state));
    }
    summary
}

pub(super) fn failed_jobs(raw: RawRuns, most: usize) -> Vec<(u64, String)> {
    let runs = raw.check_runs;
    runs.iter()
        .filter(|run| run.id > 0 && run.state() == RunState::Failed && !run.replaced_in(&runs))
        .take(most)
        .map(|run| (run.id, cut(&run.name, NAME_CUT)))
        .collect()
}

pub fn checks(text: &str) -> Result<CheckSummary, Error> {
    check_page(text).map(summary)
}

pub fn timestamp(text: &str) -> Result<u64, Error> {
    let shaped = text.len() == 20 && text.ends_with('Z');
    let ms = shaped
        .then(|| notchling_engine::sessions::iso::parse_iso_ms(text))
        .flatten()
        .ok_or(Error::Unreadable("a timestamp"))?;
    u64::try_from(ms / 1000).map_err(|_| Error::Unreadable("a timestamp"))
}

fn field<'a>(value: &'a serde_json::Value, name: &str) -> Option<&'a serde_json::Value> {
    value.as_object()?.get(name)
}

fn text_of(value: Option<&serde_json::Value>, max: usize) -> Option<String> {
    value?.as_str().map(|s| cut(s, max))
}

pub fn timeline(text: &str) -> Result<TimelinePage, Error> {
    let raw: Vec<serde_json::Value> = json(text)?;
    let events = raw
        .iter()
        .filter(|e| e.is_object())
        .map(|e| TimelineEvent {
            event: text_of(field(e, "event"), 50).unwrap_or_default(),
            label: text_of(field(e, "label").and_then(|l| field(l, "name")), LABEL_MAX),
            actor: text_of(field(e, "actor").and_then(|a| field(a, "login")), 100),
            created_at: text_of(field(e, "created_at"), 40),
            app_id: field(e, "performed_via_github_app")
                .and_then(|a| field(a, "id"))
                .and_then(serde_json::Value::as_u64),
        })
        .collect();
    Ok(TimelinePage {
        count: raw.len(),
        events,
        last: None,
    })
}

pub fn edits(text: &str) -> Result<EditHistory, Error> {
    let bad = Error::Unreadable("the edit history");
    let out: serde_json::Value = json(text)?;
    let refused = match field(&out, "errors") {
        None | Some(serde_json::Value::Null) => false,
        Some(serde_json::Value::Array(a)) => !a.is_empty(),
        Some(_) => true,
    };
    if refused {
        return Err(bad);
    }
    let node = field(&out, "data")
        .and_then(|d| field(d, "repository"))
        .and_then(|r| field(r, "issue"))
        .ok_or_else(|| bad.clone())?;
    let connection = field(node, "userContentEdits").ok_or_else(|| bad.clone())?;
    let last = match field(node, "lastEditedAt").ok_or_else(|| bad.clone())? {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(timestamp(s)?),
        _ => return Err(bad),
    };
    let nodes = field(connection, "nodes")
        .and_then(|n| n.as_array())
        .ok_or_else(|| bad.clone())?;
    let times = nodes
        .iter()
        .map(|n| match field(n, "editedAt").and_then(|t| t.as_str()) {
            Some(t) => timestamp(t),
            None => Err(bad.clone()),
        })
        .collect::<Result<Vec<u64>, Error>>()?;
    let more = field(connection, "pageInfo")
        .and_then(|p| field(p, "hasNextPage"))
        .and_then(|m| m.as_bool())
        .ok_or(bad)?;
    Ok(EditHistory { last, times, more })
}
