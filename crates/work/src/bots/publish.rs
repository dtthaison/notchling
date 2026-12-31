use super::issue_form::marker;
use super::proof::ProofV1;
use super::publish_text as text;
use super::BotStore;
use crate::bots::publish_ledger::{Intent, ResultRef, Row, Scope};
use crate::github::{
    passes,
    write::{component, repo_path, AppClient, Token},
    Error, Repo,
};
use notchling_engine::forge::github::{repo_api_url, web_url};
use notchling_engine::forge::permission::Permission;
use serde_json::{json, Value};
use std::sync::Arc;

pub const APP_LOGIN: &str = "notchling-agents[bot]";
const PUBLISH_MARKER: &str = "<!-- notchling:publish=";
const PAGE_SIZE: usize = 100;
const MAX_PAGES: u32 = 50;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Busy,
    Refused(&'static str),
    Failed(&'static str),
}

impl Failure {
    pub fn reason(self) -> &'static str {
        match self {
            Self::Busy => "publisher_busy",
            Self::Refused(reason) | Self::Failed(reason) => reason,
        }
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        match error {
            Error::Status(401) => Self::Failed("github_auth"),
            Error::Status(403) | Error::Forbidden => Self::Failed("github_forbidden"),
            Error::NotFound => Self::Failed("github_not_found"),
            Error::Status(429) | Error::RateLimited(_) => Self::Failed("github_rate"),
            Error::Unreadable(_) => Self::Failed("github_response"),
            error if passes(&error) => Self::Failed("github_down"),
            _ => Self::Failed("github_write"),
        }
    }
}

pub struct Head<'a> {
    pub issue: u64,
    pub branch: &'a str,
    pub base: &'a str,
    pub sha: &'a str,
    pub own: &'a [String],
}

pub enum Action<'a> {
    Push(Head<'a>),
    Draft {
        branch: &'a str,
        title: &'a str,
        proof: &'a ProofV1,
        summary: Option<&'a str>,
    },
    Ready {
        pull: u64,
        sha: &'a str,
    },
    Issue {
        title: &'a str,
        body: &'a str,
    },
    Child {
        parent: u64,
        title: &'a str,
        body: &'a str,
    },
    Label {
        issue: u64,
        label: &'a str,
        add: bool,
    },
    Comment {
        issue: u64,
        body: &'a str,
    },
}

impl Action<'_> {
    fn name(&self) -> &'static str {
        match self {
            Self::Push(_) => "push",
            Self::Draft { .. } => "draft_pr",
            Self::Ready { .. } => "ready",
            Self::Issue { .. } => "issue",
            Self::Child { .. } => "child",
            Self::Label { add: true, .. } => "label",
            Self::Label { add: false, .. } => "unlabel",
            Self::Comment { .. } => "comment",
        }
    }

    fn target(&self, repo: &Repo, item: &str) -> Result<(String, Option<&str>), Failure> {
        if let Self::Push(head) = self {
            if !text::valid_sha(head.base) || head.base == head.sha {
                return Err(Failure::Refused("bad_publish_target"));
            }
            return Ok((
                push_target(repo, head.issue, head.branch, head.sha)?,
                Some(head.sha),
            ));
        }
        let repo = repo.full().to_ascii_lowercase();
        let fits = |n| n > 0 && i64::try_from(n).is_ok();
        Ok(match self {
            Self::Draft { branch, proof, .. }
                if item == proof.item
                    && text::valid_sha(&proof.head)
                    && text::valid_branch(branch, proof.issue) =>
            {
                (format!("{repo}:{branch}"), Some(proof.head.as_str()))
            }
            Self::Ready { pull, sha } if fits(*pull) && text::valid_sha(sha) => {
                (format!("{repo}#{pull}"), Some(*sha))
            }
            Self::Issue { .. } => (repo, None),
            Self::Child { parent, .. } if fits(*parent) => (format!("{repo}#{parent}"), None),
            Self::Label { issue, label, .. }
                if fits(*issue)
                    && matches!(
                        *label,
                        "notchling:needs-you"
                            | "notchling:queued"
                            | "notchling:ready"
                            | "notchling:stuck"
                            | "notchling:review"
                    ) =>
            {
                (format!("{repo}#{issue}:{label}"), None)
            }
            Self::Comment { issue, .. } if fits(*issue) => (format!("{repo}#{issue}"), None),
            _ => return Err(Failure::Refused("bad_publish_target")),
        })
    }
}

pub trait Push {
    fn push(
        &self,
        head: &Head<'_>,
        token: &Token,
        gate: &dyn Fn() -> Result<(), Failure>,
    ) -> Result<(), Failure>;
}

pub struct Publisher<'a> {
    pub store: &'a BotStore,
    pub app: &'a AppClient,
    pub repo: &'a Repo,
    pub git: &'a dyn Push,
    pub token: &'a dyn Fn(bool) -> Result<Arc<Token>, Failure>,
    pub gate: &'a dyn Fn() -> Result<(), Failure>,
    pub holds_vault_value: &'a dyn Fn(&str) -> Result<bool, Failure>,
    pub now: &'a dyn Fn() -> i64,
}

fn ledger_error(_: super::StoreError) -> Failure {
    Failure::Failed("publish_ledger")
}

fn fixed_key(scope: Scope<'_>, action: &str) -> Result<String, Failure> {
    if !text::plain_id(scope.item)
        || !text::plain_id(scope.state)
        || !text::plain_id(scope.step)
        || scope.attempt < 0
    {
        return Err(Failure::Refused("bad_publish_key"));
    }
    let mut key = format!(
        "{}:{}:{}:{}:{action}",
        scope.item, scope.state, scope.attempt, scope.step
    );
    if let Some(index) = scope.index {
        key.push_str(&format!(":{index}"));
    }
    Ok(key)
}

fn push_target(repo: &Repo, issue: u64, branch: &str, sha: &str) -> Result<String, Failure> {
    if !text::valid_branch(branch, issue) || !text::valid_sha(sha) {
        return Err(Failure::Refused("bad_publish_target"));
    }
    Ok(format!("{}:{branch}", repo.full().to_ascii_lowercase()))
}

struct Call<'a> {
    publisher: &'a Publisher<'a>,
    token: Arc<Token>,
    scope: Scope<'a>,
    key: &'a str,
}

impl Publisher<'_> {
    pub fn run(&self, scope: Scope<'_>, action: Action<'_>) -> Result<Row, Failure> {
        let name = action.name();
        let (target, sha) = action.target(self.repo, scope.item)?;
        self.record(scope, name, &target, sha, |key| {
            self.act(scope, key, &action)
        })
    }

    pub fn default_branch(&self, token: &Arc<Token>) -> Result<String, Failure> {
        (self.gate)()?;
        self.app
            .default_branch(self.repo, token)?
            .filter(|branch| text::valid_base(branch))
            .ok_or(Failure::Failed("github_default_branch"))
    }

    pub fn run_push(
        &self,
        scope: Scope<'_>,
        issue: u64,
        branch: &str,
        sha: &str,
        base_of: impl FnOnce(&str, &Token) -> Result<String, Failure>,
    ) -> Result<Row, Failure> {
        (self.gate)()?;
        let target = push_target(self.repo, issue, branch, sha)?;
        self.record(scope, "push", &target, Some(sha), |_| {
            (self.gate)()?;
            let token = (self.token)(true)?;
            let branch_name = self.default_branch(&token)?;
            (self.gate)()?;
            let base = base_of(&branch_name, &token)?;
            let own = self
                .store
                .pushed(scope.organization, scope.item, &target)
                .map_err(ledger_error)?;
            self.push(
                &Head {
                    issue,
                    branch,
                    base: &base,
                    sha,
                    own: &own.all,
                },
                &token,
            )
        })
    }

    fn record(
        &self,
        scope: Scope<'_>,
        name: &str,
        target: &str,
        sha: Option<&str>,
        act: impl FnOnce(&str) -> Result<ResultRef, Failure>,
    ) -> Result<Row, Failure> {
        let key = fixed_key(scope, name)?;
        let row = self
            .store
            .publish_intent(Intent {
                key: &key,
                scope,
                action: name,
                target,
                sha,
                now: (self.now)(),
            })
            .map_err(ledger_error)?
            .ok_or(Failure::Refused("publish_key_reused"))?;
        if row.state == "done" {
            return Ok(row);
        }

        let result = act(&key);
        let empty = ResultRef::default();
        let (state, reference, error) = match &result {
            Ok(reference) => ("done", reference, None),
            Err(error @ Failure::Refused(_)) => ("refused", &empty, Some(error.reason())),
            Err(error) => ("failed", &empty, Some(error.reason())),
        };
        let row = self
            .store
            .publish_finish(&row, (self.now)(), state, reference, error)
            .map_err(ledger_error)?;
        result.map(|_| row)
    }

    fn push(&self, head: &Head<'_>, token: &Token) -> Result<ResultRef, Failure> {
        (self.gate)()?;
        self.app
            .permits(self.repo, Permission::Push)
            .map_err(|_| Failure::Refused("permission_off_push"))?;
        self.git.push(head, token, self.gate)?;
        Ok(ResultRef::default())
    }

    fn act(&self, scope: Scope<'_>, key: &str, action: &Action<'_>) -> Result<ResultRef, Failure> {
        (self.gate)()?;
        let token = (self.token)(matches!(action, Action::Push(_)))?;
        let call = Call {
            publisher: self,
            token,
            scope,
            key,
        };
        match action {
            Action::Push(head) => self.push(head, &call.token),
            Action::Draft {
                branch,
                title,
                proof,
                summary,
            } => call.draft(branch, title, proof, *summary),
            Action::Ready { pull, sha } => call.ready(*pull, sha),
            Action::Issue { title, body } => call.issue(None, title, body),
            Action::Child {
                parent,
                title,
                body,
            } => call.issue(Some(*parent), title, body),
            Action::Label { issue, label, add } => call.label(*issue, label, *add),
            Action::Comment { issue, body } => call.comment(*issue, body),
        }
    }
}

impl Call<'_> {
    fn rest(
        &self,
        method: &'static str,
        tail: &str,
        body: Option<&Value>,
    ) -> Result<Value, Failure> {
        (self.publisher.gate)()?;
        self.publisher
            .app
            .request(
                &self.token,
                method,
                &repo_path(self.publisher.repo, tail),
                body,
            )
            .map_err(Into::into)
    }

    fn safe(&self, value: &str) -> Result<(), Failure> {
        text::check_text(value)?;
        if self.token.appears_in(value) || (self.publisher.holds_vault_value)(value)? {
            return Err(Failure::Refused("secret_in_body"));
        }
        Ok(())
    }

    fn pages(
        &self,
        tail: &str,
        mut hit: impl FnMut(&Value) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        let sep = if tail.contains('?') { '&' } else { '?' };
        for page in 1..=MAX_PAGES {
            let result = self.rest(
                "GET",
                &format!("{tail}{sep}per_page={PAGE_SIZE}&page={page}"),
                None,
            )?;
            let rows = result
                .as_array()
                .ok_or(Failure::Failed("github_response"))?;
            for row in rows {
                hit(row)?;
            }
            if rows.len() < PAGE_SIZE {
                return Ok(());
            }
        }
        Err(Failure::Failed("github_lookup_limit"))
    }

    fn authored(&self, row: &Value, marker: &str) -> bool {
        row["user"]["login"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(APP_LOGIN))
            && row["body"]
                .as_str()
                .is_some_and(|s| s.lines().any(|line| line == marker))
    }

    fn reference(&self, row: &Value, kind: &str) -> Result<ResultRef, Failure> {
        let number = number(row, "number")?;
        let url = web_url(&self.publisher.repo.full(), &format!("/{kind}/{number}"));
        Ok(ResultRef {
            number: Some(number),
            url: Some(url),
        })
    }

    fn matching_pull(&self, pull: &Value, sha: &str) -> Result<ResultRef, Failure> {
        if !self.authored(pull, &marker(self.scope.item)) {
            return Err(Failure::Refused("pull_moved"));
        }
        if pull["state"].as_str() == Some("closed") && pull["merged_at"].is_null() {
            return Err(Failure::Refused("pull_closed"));
        }
        if pull["head"]["sha"].as_str() != Some(sha) {
            return Err(Failure::Refused("pull_moved"));
        }
        self.reference(pull, "pull")
    }

    fn draft(
        &self,
        branch: &str,
        title: &str,
        proof: &ProofV1,
        summary: Option<&str>,
    ) -> Result<ResultRef, Failure> {
        self.safe(title)?;
        let title = text::title(title)?;
        let raw = serde_json::to_string(proof).map_err(|_| Failure::Refused("bad_proof"))?;
        self.safe(&raw)?;
        if let Some(summary) = summary {
            self.safe(summary)?;
        }
        let body = text::draft_body(proof, summary)?;
        self.safe(&body)?;

        let target = format!(
            "{}:{branch}",
            self.publisher.repo.full().to_ascii_lowercase()
        );
        let before = self
            .publisher
            .store
            .pushed(self.scope.organization, self.scope.item, &target)
            .map_err(ledger_error)?
            .landed
            .into_iter()
            .find(|sha| *sha != proof.head);
        let head = component(&format!("{}:{branch}", self.publisher.repo.owner()));
        let mut found = None;
        self.pages(&format!("/pulls?head={head}&state=all"), |row| {
            if found.is_some() || row["head"]["ref"].as_str() != Some(branch) {
                return Err(Failure::Refused("pull_moved"));
            }
            let stale = row["state"].as_str() == Some("open") && row["body"] != body.as_str();
            let lagging = before
                .as_deref()
                .filter(|sha| stale && row["head"]["sha"].as_str() == Some(*sha));
            let pull = self.matching_pull(row, lagging.unwrap_or(&proof.head))?;
            found = Some((pull, stale));
            Ok(())
        })?;
        if let Some((pull, stale)) = found {
            if let Some(number) = pull.number.filter(|_| stale) {
                let body = json!({ "body": body });
                self.rest("PATCH", &format!("/pulls/{number}"), Some(&body))?;
            }
            return Ok(pull);
        }
        let base = self.publisher.default_branch(&self.token)?;
        let pull = self.rest(
            "POST",
            "/pulls",
            Some(&json!({
                "title": title, "body": body, "head": branch, "base": base, "draft": true,
            })),
        )?;
        self.matching_pull(&pull, &proof.head)
    }

    fn ready(&self, pull: u64, sha: &str) -> Result<ResultRef, Failure> {
        let row = self.rest("GET", &format!("/pulls/{pull}"), None)?;
        let reference = self.matching_pull(&row, sha)?;
        if reference.number != Some(pull) {
            return Err(Failure::Failed("github_response"));
        }
        match row["draft"].as_bool() {
            Some(false) => {}
            Some(true) if row["state"].as_str() == Some("open") => {
                let node = row["node_id"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 128)
                    .ok_or(Failure::Failed("github_response"))?;
                (self.publisher.gate)()?;
                self.publisher
                    .app
                    .ready(&self.token, self.publisher.repo, node)?;
            }
            _ => return Err(Failure::Refused("pull_closed")),
        }
        Ok(reference)
    }

    fn issue(&self, parent: Option<u64>, title: &str, body: &str) -> Result<ResultRef, Failure> {
        self.safe(title)?;
        self.safe(body)?;
        let title = text::title(title)?;
        let item_marker = marker(self.scope.item);
        let marker = format!("{PUBLISH_MARKER}{} -->", self.key);
        let body = format!(
            "{}\n\n{item_marker}\n{marker}",
            text::supplied(body)?.trim_end()
        );
        self.safe(&body)?;

        let creator = component(APP_LOGIN);
        let mut found = None;
        let mut untracked_legacy = false;
        self.pages(&format!("/issues?creator={creator}&state=all"), |row| {
            if row.get("pull_request").is_some() {
                return Ok(());
            }
            if self.authored(row, &marker) {
                if found.replace(row.clone()).is_some() {
                    return Err(Failure::Refused("issue_duplicate"));
                }
            } else if !untracked_legacy
                && self.authored(row, &item_marker)
                && !row["body"]
                    .as_str()
                    .unwrap_or_default()
                    .lines()
                    .any(|line| line.starts_with(PUBLISH_MARKER))
            {
                untracked_legacy = self
                    .publisher
                    .store
                    .filed_issue(
                        self.scope.organization,
                        self.scope.project,
                        self.publisher.repo,
                        number(row, "number")?,
                        Some(self.scope.item),
                    )
                    .map_err(ledger_error)?
                    .is_none();
            }
            Ok(())
        })?;
        let row = match found {
            Some(row) => row,
            None if untracked_legacy => return Err(Failure::Refused("issue_duplicate")),
            None => self.rest(
                "POST",
                "/issues",
                Some(&json!({"title": title, "body": body})),
            )?,
        };
        if !self.authored(&row, &marker) {
            return Err(Failure::Failed("github_response"));
        }
        let reference = self.reference(&row, "issues")?;
        if let Some(parent) = parent {
            self.link(parent, number(&row, "number")?, number(&row, "id")?)?;
        }
        Ok(reference)
    }

    fn link(&self, parent: u64, child: u64, id: u64) -> Result<(), Failure> {
        if parent == child {
            return Err(Failure::Refused("issue_parent"));
        }
        match self.rest("GET", &format!("/issues/{child}/parent"), None) {
            Ok(row)
                if number(&row, "number")? == parent
                    && row["repository_url"].as_str()
                        == Some(repo_api_url(&self.publisher.repo.full(), "").as_str()) =>
            {
                return Ok(())
            }
            Ok(_) => return Err(Failure::Refused("issue_parent")),
            Err(Failure::Failed("github_not_found")) => {}
            Err(error) => return Err(error),
        }
        self.rest(
            "POST",
            &format!("/issues/{parent}/sub_issues"),
            Some(&json!({
                "sub_issue_id": id, "replace_parent": false,
            })),
        )?;
        Ok(())
    }

    fn label(&self, issue: u64, label: &str, add: bool) -> Result<ResultRef, Failure> {
        let path = format!("/issues/{issue}/labels");
        let mut present = false;
        self.pages(&path, |row| {
            let name = row["name"]
                .as_str()
                .ok_or(Failure::Failed("github_response"))?;
            present |= name.eq_ignore_ascii_case(label);
            Ok(())
        })?;
        match (present, add) {
            (false, true) => {
                self.rest("POST", &path, Some(&json!({"labels": [label]})))?;
            }
            (true, false) => {
                self.rest("DELETE", &format!("{path}/{}", component(label)), None)?;
            }
            _ => {}
        }
        Ok(ResultRef {
            number: Some(issue),
            url: None,
        })
    }

    fn comment(&self, issue: u64, body: &str) -> Result<ResultRef, Failure> {
        self.safe(body)?;
        let marker = format!("<!-- notchling:status item={} -->", self.scope.item);
        let body = format!("{}\n\n{marker}", text::supplied(body)?.trim_end());
        self.safe(&body)?;
        let path = format!("/issues/{issue}/comments");
        let mut existing = None;
        self.pages(&path, |row| {
            if self.authored(row, &marker) && existing.replace(row.clone()).is_some() {
                return Err(Failure::Refused("comment_duplicate"));
            }
            Ok(())
        })?;
        let id = match existing {
            Some(row) => {
                let id = number(&row, "id")?;
                if row["body"].as_str() != Some(&body) {
                    self.rest(
                        "PATCH",
                        &format!("/issues/comments/{id}"),
                        Some(&json!({"body": body})),
                    )?;
                }
                id
            }
            None => {
                let row = self.rest("POST", &path, Some(&json!({"body": body})))?;
                number(&row, "id")?
            }
        };
        Ok(ResultRef {
            number: Some(id),
            url: Some(web_url(
                &self.publisher.repo.full(),
                &format!("/issues/{issue}#issuecomment-{id}"),
            )),
        })
    }
}

fn number(value: &Value, key: &str) -> Result<u64, Failure> {
    value[key]
        .as_u64()
        .filter(|n| *n > 0 && i64::try_from(*n).is_ok())
        .ok_or(Failure::Failed("github_response"))
}

#[cfg(test)]
#[path = "publish_tests.rs"]
mod tests;
