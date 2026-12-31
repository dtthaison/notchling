use super::{
    api::system_clock,
    types::Error,
    write::{WriteResponse, WriteTransport},
};
use notchling_engine::bridge::net::files::iso8601;
use serde_json::{json, Value};
use std::sync::Mutex;

pub const FAKE_JWT: &str = "fake.jwt.value";
pub const FAKE_TOKEN: &str = concat!(
    "ghs",
    "_1234567_",
    "eyJGYWtlIjoiSGVhZGVyMSJ9",
    ".",
    "eyJNYWRlVXAiOiJGb3JUZXN0cyIsIkJvZHkiOiJQYXJ0T25lMjM0NTY3ODkwQWJDZEVmR2hJ",
    "aktsTW5PcFFyU3RVdld4WXpfUGFydFR3bzIzNDU2Nzg5MEFiQ2RFZkdoSWpLbE1uT3BRclN0",
    "VXZXeFl6X1BhcnRUaHJlZTIzNDU2Nzg5MEFiQ2RFZkdoSWpLbE1uT3BRclN0VXZXeFl6_Zm91",
    ".",
    "RmFrZVNpZ25hdHVyZU9uZTIzNDU2Nzg5MA-QWJDZEVmR2hJaktsTW5PcFFyU3RVdld4WXpf",
    "VHdvMjM0NTY3ODkwQWJDZEVmR2hJaktsTW5PcFFyU3RV_c2hvcnQ"
);
pub const FAKE_OLD_TOKEN: &str = concat!("ghs", "_FakeInstallationToken0123456789");
const APP: &str = "notchling-agents[bot]";
const HEAD_KEY: &str = "\"head\": \"";

#[derive(Default)]
struct State {
    statuses: Vec<Value>,
    calls: Vec<(String, String)>,
    pulls: Vec<Value>,
    issues: Vec<Value>,
    comments: Vec<Value>,
    labels: Vec<(u64, String)>,
    reviews: Vec<Value>,
    parents: Vec<(u64, u64)>,
    mints: u32,
    next: u64,
    fail: Vec<(String, String, u16)>,
    reject_token: bool,
}

pub struct FakeWrite {
    token: String,
    repo: String,
    default_branch: String,
    state: Mutex<State>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn reply(status: u16, body: Value) -> Result<WriteResponse, Error> {
    Ok(WriteResponse {
        status,
        body: body.to_string().into_bytes(),
    })
}

fn number(path: &str, prefix: &str) -> Option<u64> {
    path.strip_prefix(prefix)?.split('/').next()?.parse().ok()
}

fn reviews_of(tail: &str) -> Option<u64> {
    tail.strip_prefix("/pulls/")?
        .strip_suffix("/reviews")?
        .parse()
        .ok()
}

fn proof_head(body: &str) -> String {
    body.find(HEAD_KEY)
        .map(|at| {
            body[at + HEAD_KEY.len()..]
                .chars()
                .take_while(|c| *c != '"')
                .collect()
        })
        .unwrap_or_default()
}

impl FakeWrite {
    pub fn new(repo: &str) -> Self {
        Self {
            token: FAKE_TOKEN.into(),
            repo: repo.into(),
            default_branch: "main".into(),
            state: Mutex::new(State {
                next: 100,
                ..State::default()
            }),
        }
    }

    pub fn with_token(mut self, token: &str) -> Self {
        self.token = token.into();
        self
    }

    pub fn with_default_branch(mut self, branch: &str) -> Self {
        self.default_branch = branch.into();
        self
    }

    pub fn calls(&self) -> Vec<(String, String)> {
        lock(&self.state).calls.clone()
    }

    pub fn acts(&self) -> Vec<(String, String)> {
        self.calls()
            .into_iter()
            .filter(|(m, p)| m != "GET" && !p.ends_with("/access_tokens"))
            .collect()
    }

    pub fn mints(&self) -> u32 {
        lock(&self.state).mints
    }

    pub fn fail_next(&self, method: &str, contains: &str, status: u16) {
        lock(&self.state)
            .fail
            .push((method.into(), contains.into(), status));
    }

    pub fn reject_token(&self) {
        lock(&self.state).reject_token = true;
    }

    pub fn pulls(&self) -> Vec<Value> {
        lock(&self.state).pulls.clone()
    }

    pub fn reviews(&self) -> Vec<Value> {
        lock(&self.state).reviews.clone()
    }

    pub fn add_review(&self, pull: u64, commit: &str, login: &str) {
        let mut state = lock(&self.state);
        state.next += 1;
        let id = state.next;
        state.reviews.push(json!({
            "id": id, "pull": pull, "commit_id": commit, "event": "COMMENT",
            "user": {"login": login},
            "html_url": format!("https://github.com/{}/pull/{pull}#pullrequestreview-{id}", self.repo),
        }));
    }

    pub fn issues(&self) -> Vec<Value> {
        lock(&self.state).issues.clone()
    }

    pub fn statuses(&self) -> Vec<Value> {
        lock(&self.state).statuses.clone()
    }

    pub fn comments(&self) -> Vec<Value> {
        lock(&self.state).comments.clone()
    }

    pub fn labels(&self, issue: u64) -> Vec<String> {
        lock(&self.state)
            .labels
            .iter()
            .filter(|(n, _)| *n == issue)
            .map(|(_, l)| l.clone())
            .collect()
    }

    pub fn parent(&self, child: u64) -> Option<u64> {
        lock(&self.state)
            .parents
            .iter()
            .find(|(c, _)| *c == child)
            .map(|(_, p)| *p)
    }

    pub fn add_issue(&self, number: u64, body: &str, login: &str) {
        lock(&self.state).issues.push(json!({
            "number": number, "id": number + 9000, "body": body, "user": {"login": login}, "title": "t",
        }));
    }

    pub fn set_pull_head(&self, number: u64, sha: &str) {
        for pull in &mut lock(&self.state).pulls {
            if pull["number"] == number {
                pull["head"]["sha"] = json!(sha);
            }
        }
    }

    pub fn close_pull(&self, number: u64) {
        for pull in &mut lock(&self.state).pulls {
            if pull["number"] == number {
                pull["state"] = json!("closed");
                pull["merged_at"] = Value::Null;
            }
        }
    }

    pub fn merge_pull(&self, number: u64) {
        for pull in &mut lock(&self.state).pulls {
            if pull["number"] == number {
                pull["state"] = json!("closed");
                pull["draft"] = json!(false);
                pull["merged_at"] = json!("2026-11-09T00:00:00Z");
            }
        }
    }

    pub fn seen_anywhere(&self, text: &str) -> bool {
        let state = lock(&self.state);
        state
            .calls
            .iter()
            .any(|(m, p)| m.contains(text) || p.contains(text))
            || state
                .pulls
                .iter()
                .chain(&state.issues)
                .chain(&state.comments)
                .chain(&state.reviews)
                .any(|v| v.to_string().contains(text))
    }
}

impl WriteTransport for FakeWrite {
    fn send(
        &self,
        method: &'static str,
        path: &str,
        body: Option<&Value>,
        bearer: &str,
    ) -> Result<WriteResponse, Error> {
        let mut state = lock(&self.state);
        state.calls.push((method.into(), path.into()));
        if let Some(at) = state
            .fail
            .iter()
            .position(|(m, p, _)| m == method && path.contains(p.as_str()))
        {
            let (_, _, status) = state.fail.remove(at);
            return reply(status, json!({"message": "fail"}));
        }
        let (route, query) = path.split_once('?').unwrap_or((path, ""));
        let base = format!("/repos/{}", self.repo);
        let tail = route.strip_prefix(base.as_str()).unwrap_or(route);
        let app_call = tail == "/installation" || route.starts_with("/app/");
        if app_call && bearer != FAKE_JWT {
            return reply(401, json!({}));
        }
        if !app_call && (state.reject_token || bearer != self.token) {
            return reply(401, json!({}));
        }
        let page = query
            .split('&')
            .find_map(|q| q.strip_prefix("page="))
            .and_then(|p| p.parse::<usize>().ok())
            .unwrap_or(1);
        let paged = |rows: Vec<Value>| -> Value {
            Value::Array(rows.into_iter().skip((page - 1) * 100).take(100).collect())
        };
        match (method, tail) {
            ("GET", "/installation") => reply(200, json!({"id": 42})),
            ("POST", _) if route == "/app/installations/42/access_tokens" => {
                state.mints += 1;
                reply(
                    201,
                    json!({"token": self.token, "expires_at": iso8601(((system_clock() + 3600) * 1000) as i64)}),
                )
            }
            ("GET", "") => reply(200, json!({"default_branch": self.default_branch})),
            ("GET", "/pulls") => {
                let head = query
                    .split('&')
                    .find_map(|q| q.strip_prefix("head="))
                    .unwrap_or("");
                let branch = head.rsplit("%3A").next().unwrap_or("").replace("%2F", "/");
                let rows = state
                    .pulls
                    .iter()
                    .filter(|p| p["head"]["ref"] == branch.as_str())
                    .cloned()
                    .collect();
                reply(200, paged(rows))
            }
            ("POST", "/pulls") => {
                let body = body.cloned().unwrap_or_default();
                state.next += 1;
                let number = state.next;
                let pull = json!({
                    "number": number, "node_id": format!("PR_{number}"), "state": "open",
                    "draft": body["draft"], "body": body["body"], "title": body["title"],
                    "user": {"login": APP},
                    "head": {"ref": body["head"], "sha": proof_head(body["body"].as_str().unwrap_or(""))},
                });
                state.pulls.push(pull.clone());
                reply(201, pull)
            }
            ("GET", _) if reviews_of(tail).is_some() => {
                let n = reviews_of(tail).unwrap_or(0);
                let rows = state
                    .reviews
                    .iter()
                    .filter(|r| r["pull"] == n)
                    .cloned()
                    .collect();
                reply(200, paged(rows))
            }
            ("POST", _) if reviews_of(tail).is_some() => {
                let n = reviews_of(tail).unwrap_or(0);
                let body = body.cloned().unwrap_or_default();
                state.next += 1;
                let id = state.next;
                let review = json!({
                    "id": id, "pull": n, "commit_id": body["commit_id"], "event": body["event"],
                    "body": body["body"], "comments": body["comments"], "user": {"login": APP},
                    "html_url": format!("https://github.com/{}/pull/{n}#pullrequestreview-{id}", self.repo),
                });
                state.reviews.push(review.clone());
                reply(200, review)
            }
            ("GET", _) if number(tail, "/pulls/").is_some() => {
                let n = number(tail, "/pulls/").unwrap_or(0);
                match state.pulls.iter().find(|p| p["number"] == n) {
                    Some(p) => reply(200, p.clone()),
                    None => reply(404, json!({})),
                }
            }
            ("POST", "/graphql")
                if body.is_some_and(|b| {
                    b["query"]
                        .as_str()
                        .is_some_and(|q| q.contains("setIssueStatus("))
                }) =>
            {
                let input = body
                    .map(|b| b["variables"]["input"].clone())
                    .unwrap_or_default();
                state.statuses.push(input.clone());
                reply(
                    200,
                    json!({"data":{"setIssueStatus":{"issue":{"id":input["issueId"],"status":{"id":input["statusId"]}}}}}),
                )
            }
            ("POST", "/graphql") => {
                let id = body
                    .map(|b| b["variables"]["id"].clone())
                    .unwrap_or_default();
                for pull in &mut state.pulls {
                    if pull["node_id"] == id {
                        pull["draft"] = json!(false);
                    }
                }
                reply(
                    200,
                    json!({"data": {"markPullRequestReadyForReview": {"pullRequest": {"id": id, "isDraft": false}}}}),
                )
            }
            ("GET", "/issues") => {
                let rows = state.issues.clone();
                reply(200, paged(rows))
            }
            ("POST", "/issues") => {
                let body = body.cloned().unwrap_or_default();
                state.next += 1;
                let n = state.next;
                let issue = json!({"number": n, "id": n + 9000, "body": body["body"], "title": body["title"], "user": {"login": APP}});
                state.issues.push(issue.clone());
                reply(201, issue)
            }
            ("GET", _) if tail.ends_with("/parent") => {
                let child = number(tail, "/issues/").unwrap_or(0);
                match state.parents.iter().find(|(c, _)| *c == child) {
                    Some((_, p)) => reply(
                        200,
                        json!({"number": p, "repository_url": format!("https://api.github.com/repos/{}", self.repo)}),
                    ),
                    None => reply(404, json!({})),
                }
            }
            ("POST", _) if tail.ends_with("/sub_issues") => {
                let parent = number(tail, "/issues/").unwrap_or(0);
                let id = body.and_then(|b| b["sub_issue_id"].as_u64()).unwrap_or(0);
                let child = state
                    .issues
                    .iter()
                    .find(|i| i["id"] == id)
                    .and_then(|i| i["number"].as_u64());
                match child {
                    Some(child) => {
                        state.parents.push((child, parent));
                        reply(201, json!({}))
                    }
                    None => reply(404, json!({})),
                }
            }
            ("GET", _) if tail.ends_with("/labels") => {
                let n = number(tail, "/issues/").unwrap_or(0);
                let rows = state
                    .labels
                    .iter()
                    .filter(|(i, _)| *i == n)
                    .map(|(_, l)| json!({"name": l}))
                    .collect();
                reply(200, paged(rows))
            }
            ("POST", _) if tail.ends_with("/labels") => {
                let n = number(tail, "/issues/").unwrap_or(0);
                for label in body
                    .and_then(|b| b["labels"].as_array())
                    .cloned()
                    .unwrap_or_default()
                {
                    state.labels.push((n, label.as_str().unwrap_or("").into()));
                }
                reply(200, json!([]))
            }
            ("DELETE", _) if tail.contains("/labels/") => {
                let n = number(tail, "/issues/").unwrap_or(0);
                let name = tail.rsplit('/').next().unwrap_or("").replace("%3A", ":");
                state.labels.retain(|(i, l)| !(*i == n && *l == name));
                reply(200, json!([]))
            }
            ("GET", _) if tail.ends_with("/comments") => {
                let n = number(tail, "/issues/").unwrap_or(0);
                let rows = state
                    .comments
                    .iter()
                    .filter(|c| c["issue"] == n)
                    .cloned()
                    .collect();
                reply(200, paged(rows))
            }
            ("POST", _) if tail.ends_with("/comments") => {
                let n = number(tail, "/issues/").unwrap_or(0);
                state.next += 1;
                let id = state.next;
                let comment = json!({"id": id, "issue": n, "body": body.map(|b| b["body"].clone()), "user": {"login": APP}});
                state.comments.push(comment.clone());
                reply(201, comment)
            }
            ("PATCH", _) if number(tail, "/pulls/").is_some() => {
                let n = number(tail, "/pulls/").unwrap_or(0);
                for pull in &mut state.pulls {
                    if pull["number"] == n {
                        pull["body"] = body.map(|b| b["body"].clone()).unwrap_or_default();
                    }
                }
                reply(200, json!({}))
            }
            ("PATCH", _) if tail.starts_with("/issues/comments/") => {
                let id = number(tail, "/issues/comments/").unwrap_or(0);
                for comment in &mut state.comments {
                    if comment["id"] == id {
                        comment["body"] = body.map(|b| b["body"].clone()).unwrap_or_default();
                    }
                }
                reply(200, json!({}))
            }
            _ => reply(404, json!({})),
        }
    }
}
