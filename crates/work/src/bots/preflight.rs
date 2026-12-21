use super::publish::APP_LOGIN;
use crate::github::types::hash_text;
use crate::github::{timestamp, Error, GitHub, Page, Repo, TimelineEvent, Untrusted};

pub const QUEUED: &str = "notchling:queued";
pub const STUCK: &str = "notchling:stuck";
const PER_PAGE: usize = 100;
const MAX_PAGES: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    PullRequest,
    NotOpen,
    NotFiled,
    Stuck,
    NotQueued,
    NoQueueEvent,
    NotMaintainer,
    Unqueued,
    Renamed,
    Edited,
    EditsTooLong,
    TextChanged,
}

impl Reason {
    pub fn code(self) -> &'static str {
        match self {
            Reason::PullRequest => "pull_request",
            Reason::NotOpen => "not_open",
            Reason::NotFiled => "not_filed",
            Reason::Stuck => "stuck",
            Reason::NotQueued => "not_queued",
            Reason::NoQueueEvent => "no_queue_event",
            Reason::NotMaintainer => "not_maintainer",
            Reason::Unqueued => "unqueued",
            Reason::Renamed => "renamed",
            Reason::Edited | Reason::EditsTooLong => "edited",
            Reason::TextChanged => "text_changed",
        }
    }

    pub fn edited(self) -> bool {
        matches!(
            self,
            Reason::Renamed | Reason::Edited | Reason::EditsTooLong | Reason::TextChanged
        )
    }

    pub fn closes(self) -> bool {
        matches!(
            self,
            Reason::PullRequest
                | Reason::NotOpen
                | Reason::NotQueued
                | Reason::NoQueueEvent
                | Reason::Unqueued
        )
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Checked {
    pub title: Untrusted,
    pub body: Untrusted,
    pub title_sha256: String,
    pub body_sha256: String,
    pub sha256: String,
    pub author: String,
    pub labels: Vec<String>,
    pub labeled_at: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Preflight {
    Ready(Checked),
    Refused(Reason),
    Failed(Error),
}

impl Preflight {
    pub fn ready(self) -> Option<Checked> {
        match self {
            Preflight::Ready(checked) => Some(checked),
            _ => None,
        }
    }
}

pub fn text_sha256(title: &str, body: &str) -> String {
    hash_text(&format!("{title}\n{body}"))
}

fn is_maintainer(login: Option<&str>, repo: &Repo) -> bool {
    login.is_some_and(|l| l.eq_ignore_ascii_case(repo.owner()))
}

fn is_queue_event(event: &TimelineEvent, kind: &str) -> bool {
    event.event == kind && event.label.as_deref() == Some(QUEUED)
}

fn when(event: &TimelineEvent) -> Result<u64, Error> {
    timestamp(event.created_at.as_deref().unwrap_or_default())
}

fn timeline(github: &dyn GitHub, repo: &Repo, number: u64) -> Result<Vec<TimelineEvent>, Error> {
    let mut events = Vec::new();
    for page in 1..=MAX_PAGES {
        let Page::Fresh { value, .. } = github.issue_timeline(repo, number, page)? else {
            return Err(Error::Unreadable("the timeline"));
        };
        events.extend(value.events);
        if value.count < PER_PAGE {
            return Ok(events);
        }
    }
    Err(Error::Unreadable("the timeline is too long"))
}

pub fn check(
    github: &dyn GitHub,
    repo: &Repo,
    number: u64,
    expect_sha256: Option<&str>,
) -> Preflight {
    check_filed(github, repo, number, expect_sha256, &Adders::none())
}

pub struct Adders<'a> {
    pub filed: &'a dyn Fn(u64) -> bool,
    pub by_policy: &'a dyn Fn(u64) -> bool,
    pub auto_queued: &'a dyn Fn(&str, u64) -> bool,
}

impl Adders<'static> {
    pub fn none() -> Adders<'static> {
        Adders {
            filed: &|_| false,
            by_policy: &|_| false,
            auto_queued: &|_, _| false,
        }
    }
}

pub fn check_filed(
    github: &dyn GitHub,
    repo: &Repo,
    number: u64,
    expect_sha256: Option<&str>,
    adders: &Adders<'_>,
) -> Preflight {
    match run(github, repo, number, expect_sha256, adders) {
        Ok(Ok(checked)) => Preflight::Ready(checked),
        Ok(Err(reason)) => Preflight::Refused(reason),
        Err(error) => Preflight::Failed(error),
    }
}

type Step = Result<Result<Checked, Reason>, Error>;

fn is_app(login: &str) -> bool {
    let app = APP_LOGIN.trim_end_matches("[bot]");
    login.eq_ignore_ascii_case(APP_LOGIN) || login.eq_ignore_ascii_case(app)
}

fn run(
    github: &dyn GitHub,
    repo: &Repo,
    number: u64,
    expect_sha256: Option<&str>,
    adders: &Adders<'_>,
) -> Step {
    let Page::Fresh { value: issue, .. } = github.issue(repo, number, None)? else {
        return Err(Error::Unreadable("the issue"));
    };
    if issue.is_pull_request {
        return Ok(Err(Reason::PullRequest));
    }
    if issue.state != "open" {
        return Ok(Err(Reason::NotOpen));
    }
    if is_app(&issue.author) && !(adders.filed)(number) {
        return Ok(Err(Reason::NotFiled));
    }
    if issue.has_label(STUCK) {
        return Ok(Err(Reason::Stuck));
    }
    if !issue.has_label(QUEUED) {
        return Ok(Err(Reason::NotQueued));
    }

    let events = timeline(github, repo, number)?;
    let Some(last) = events.iter().rposition(|e| is_queue_event(e, "labeled")) else {
        return Ok(Err(Reason::NoQueueEvent));
    };
    let actor = events[last].actor.as_deref();
    let by_app = actor.is_some_and(is_app) && is_app(&issue.author) && (adders.by_policy)(number);
    let by_auto_queue = actor.is_some_and(|login| (adders.auto_queued)(login, number));
    if !is_maintainer(actor, repo) && !by_app && !by_auto_queue {
        return Ok(Err(Reason::NotMaintainer));
    }
    if events[last + 1..]
        .iter()
        .any(|e| is_queue_event(e, "unlabeled"))
    {
        return Ok(Err(Reason::Unqueued));
    }
    let labeled_at = when(&events[last])?;

    for event in events.iter().filter(|e| e.event == "renamed") {
        if when(event)? >= labeled_at {
            return Ok(Err(Reason::Renamed));
        }
    }
    let Page::Fresh { value: edits, .. } = github.issue_edits(repo, number)? else {
        return Err(Error::Unreadable("the edit history"));
    };
    if edits.last.is_some_and(|t| t >= labeled_at) {
        return Ok(Err(Reason::Edited));
    }
    if edits.more {
        return Ok(Err(Reason::EditsTooLong));
    }
    if edits.times.iter().any(|t| *t >= labeled_at) {
        return Ok(Err(Reason::Edited));
    }

    let title = issue.title.expose().to_string();
    let body = issue.body.expose().to_string();
    if title.is_empty() || title.contains(['\n', '\r']) {
        return Err(Error::Unreadable("the issue's title is not a single line"));
    }
    let sha256 = text_sha256(&title, &body);
    if expect_sha256.is_some_and(|want| !want.eq_ignore_ascii_case(&sha256)) {
        return Ok(Err(Reason::TextChanged));
    }
    Ok(Ok(Checked {
        title_sha256: hash_text(&title),
        body_sha256: hash_text(&body),
        sha256,
        author: issue.author.clone(),
        labels: issue.labels.clone(),
        labeled_at,
        title: issue.title,
        body: issue.body,
    }))
}
