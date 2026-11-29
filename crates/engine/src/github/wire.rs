use super::model::{CheckSummary, Diff, Issue, Pull, PullFile, MAX_DIFF, MAX_FAILING, NAME_CUT};
use super::types::{hash_text, Error, Untrusted};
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
}

#[derive(Deserialize)]
struct RawPull {
    number: u64,
    title: Option<String>,
    body: Option<String>,
    draft: Option<bool>,
    updated_at: String,
    head: Branch,
    base: Branch,
    user: Option<User>,
    #[serde(default)]
    labels: Vec<Label>,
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
    user: Option<User>,
    #[serde(default)]
    labels: Vec<Label>,
    pull_request: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct RawRun {
    name: String,
    status: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct RawRuns {
    total_count: u64,
    #[serde(default)]
    check_runs: Vec<RawRun>,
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
        base_ref: cut(&raw.base.name, REF_MAX),
        author: author(raw.user),
        is_draft: raw.draft.unwrap_or(false),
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
        state: cut(&raw.state, 20),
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
    if text.len() <= MAX_DIFF {
        return Diff {
            text: Untrusted::new(text.into()),
            truncated: false,
        };
    }
    let mut end = MAX_DIFF;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Diff {
        text: Untrusted::new(text[..end].into()),
        truncated: true,
    }
}

pub fn checks(text: &str) -> Result<CheckSummary, Error> {
    let raw: RawRuns = json(text)?;
    let mut summary = CheckSummary {
        truncated: raw.total_count > raw.check_runs.len() as u64,
        ..CheckSummary::default()
    };
    for run in raw.check_runs {
        summary.total += 1;
        if run.status != "completed" {
            summary.pending += 1;
            continue;
        }
        match run.conclusion.as_deref() {
            Some("success" | "neutral" | "skipped") => summary.passed += 1,
            _ => {
                summary.failed += 1;
                if summary.failing.len() < MAX_FAILING {
                    summary.failing.push(cut(&run.name, NAME_CUT));
                }
            }
        }
    }
    Ok(summary)
}
