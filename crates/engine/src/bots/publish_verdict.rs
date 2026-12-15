use super::publish::Failure;
use super::publish_ledger::{Intent, ResultRef, Row, Scope};
use super::publish_text::check_text;
use super::verdict_state::VerdictRow;
use super::verify_post::Draft;
use super::verify_settings::VerifySettings;
use super::BotStore;
use crate::github::write::{repo_path, AppClient, Token};
use crate::github::{Error, GitHub, Repo};
use rusqlite::{params, OptionalExtension};
use serde_json::json;
use std::sync::Arc;

const MUTATION: &str =
    "mutation($input:SetIssueStatusInput!){setIssueStatus(input:$input){issue{id status{id}}}}";
const DB: Failure = Failure::Failed("ledger");
pub const MISSING: Failure = Failure::Refused("missing_permission");

pub struct VerdictPublisher<'a> {
    pub store: &'a BotStore,
    pub app: &'a AppClient,
    pub token: &'a Arc<Token>,
    pub reads: &'a dyn GitHub,
    pub organization: &'a str,
    pub login: &'a str,
    pub repo: &'a Repo,
    pub verdict: &'a VerdictRow,
    pub settings: &'a VerifySettings,
    pub now: i64,
    pub gate: &'a dyn Fn() -> Result<(), Failure>,
}

pub struct Move<'a> {
    pub issue_id: &'a str,
    pub status_id: &'a str,
    pub duplicate_id: Option<&'a str>,
    pub name: &'a str,
}

pub fn github_failure(error: Error) -> Failure {
    match error {
        Error::Status(403) | Error::Forbidden => MISSING,
        _ => error.into(),
    }
}

pub fn send_status(
    app: &AppClient,
    token: &Arc<Token>,
    input: serde_json::Value,
) -> Result<(), Failure> {
    let body = json!({"query":MUTATION,"variables":{"input":input}});
    let answer = app
        .request(token, "POST", "/graphql", Some(&body))
        .map_err(github_failure)?;
    if answer["errors"]
        .as_array()
        .is_some_and(|errors| errors.iter().any(|e| e["type"] == "FORBIDDEN"))
    {
        return Err(MISSING);
    }
    let changed = &answer["data"]["setIssueStatus"]["issue"];
    if !answer["errors"].is_null()
        || changed["id"] != input["issueId"]
        || changed["status"]["id"] != input["statusId"]
    {
        return Err(Failure::Failed("status_response"));
    }
    Ok(())
}

pub fn quota_key(project: &str) -> String {
    format!("verify-post:{project}")
}

impl VerdictPublisher<'_> {
    fn publish(
        &self,
        action: &str,
        quota: &'static str,
        target: &str,
        recovered: Option<ResultRef>,
        write: impl FnOnce() -> Result<ResultRef, Failure>,
    ) -> Result<Row, Failure> {
        (self.gate)()?;
        let v = self.verdict;
        let item = format!("{}#{}", self.repo.full().to_ascii_lowercase(), v.number);
        let key = format!("verify:{item}:{}:{}:{action}", v.issue_hash, v.outcome);
        let scope = Scope {
            organization: self.organization,
            project: &v.project,
            item: &item,
            state: "verify",
            attempt: 0,
            step: action,
            index: None,
            run: None,
        };
        let intent = Intent {
            key: &key,
            scope,
            action,
            target,
            sha: v.posting.base.as_deref(),
            now: self.now,
        };
        let row = self.store.verdict_intent(
            intent,
            quota,
            self.settings.cap(quota),
            recovered.is_some(),
        )?;
        if row.state == "done" {
            return Ok(row);
        }
        let result = if let Some(found) = recovered {
            Ok(found)
        } else {
            (self.gate)().and_then(|()| write())
        };
        match result {
            Ok(found) => self
                .store
                .publish_finish(&row, self.now, "done", &found, None)
                .map_err(|_| DB),
            Err(error) => {
                self.store
                    .publish_finish(
                        &row,
                        self.now,
                        "failed",
                        &ResultRef::default(),
                        Some(error.reason()),
                    )
                    .map_err(|_| DB)?;
                Err(error)
            }
        }
    }

    fn url(&self) -> String {
        format!(
            "https://github.com/{}/issues/{}",
            self.repo.full(),
            self.verdict.number
        )
    }

    pub fn comment_verdict(&self, draft: &Draft) -> Result<Row, Failure> {
        check_text(&draft.body)?;
        if self.token.appears_in(&draft.body) || !draft.body.ends_with(&draft.marker) {
            return Err(Failure::Refused("unsafe_body"));
        }
        let n = self.verdict.number;
        let found = self
            .reads
            .issue_comments(self.repo, n)
            .map_err(github_failure)?
            .into_iter()
            .find(|c| {
                c.author.eq_ignore_ascii_case(self.login)
                    && c.body
                        .expose()
                        .lines()
                        .any(|line| line.trim() == draft.marker)
            });
        let comment = |id| ResultRef {
            number: Some(id),
            url: Some(format!("{}#issuecomment-{id}", self.url())),
        };
        self.publish(
            "comment_verdict",
            "comments",
            &self.url(),
            found.map(|c| comment(c.id)),
            || {
                let path = repo_path(self.repo, &format!("/issues/{n}/comments"));
                let value = self
                    .app
                    .request(self.token, "POST", &path, Some(&json!({"body":draft.body})))
                    .map_err(github_failure)?;
                let id = value["id"]
                    .as_u64()
                    .filter(|n| *n > 0)
                    .ok_or(Failure::Failed("comment_response"))?;
                Ok(comment(id))
            },
        )
    }

    pub fn set_status(&self, change: Move<'_>) -> Result<Row, Failure> {
        let mut input = json!({"issueId":change.issue_id,"statusId":change.status_id});
        match (change.name, change.duplicate_id) {
            ("Duplicate", Some(id)) if id != change.issue_id => {
                input["duplicateIssueId"] = json!(id)
            }
            ("Todo" | "Not planned", None) => {}
            _ => return Err(Failure::Refused("invalid_status")),
        }
        self.publish("set_status", "status", change.name, None, || {
            send_status(self.app, self.token, input)?;
            Ok(ResultRef {
                number: Some(self.verdict.number),
                url: Some(self.url()),
            })
        })
    }

    pub fn add_label(&self) -> Result<Row, Failure> {
        let n = self.verdict.number;
        let label = super::preflight::QUEUED;
        self.publish("add_label", "labels", label, None, || {
            let path = repo_path(self.repo, &format!("/issues/{n}/labels"));
            self.app
                .request(self.token, "POST", &path, Some(&json!({"labels":[label]})))
                .map_err(github_failure)?;
            Ok(ResultRef {
                number: Some(n),
                url: Some(self.url()),
            })
        })
    }
}

impl BotStore {
    pub fn label_added(
        &self,
        repo: &str,
        number: u64,
        issue_hash: &str,
        outcome: &str,
    ) -> rusqlite::Result<bool> {
        let item = format!("{}#{number}", repo.to_ascii_lowercase());
        let key = format!("verify:{item}:{issue_hash}:{outcome}:add_label");
        let found: Option<i64> = self
            .lock()
            .query_row(
                "SELECT 1 FROM bot_publishes WHERE key = ?1 AND item = ?2 AND action = 'add_label' AND state = 'done'",
                params![key, item],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    fn verdict_intent(
        &self,
        i: Intent<'_>,
        quota: &'static str,
        cap: u32,
        recovered: bool,
    ) -> Result<Row, Failure> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|_| DB)?;
        let old=tx.query_row("SELECT key,item,action,target,state,sha,number,url,created_ms,error FROM bot_publishes WHERE key=?1", [i.key],super::publish_ledger::read).optional().map_err(|_|DB)?;
        if let Some(row) = old {
            if row.target != i.target || row.action != i.action {
                return Err(Failure::Refused("changed_target"));
            }
            return Ok(row);
        }
        if !recovered
            && !Self::reserve_quota(&tx, &quota_key(i.scope.project), quota, cap, i.now)
                .map_err(|_| DB)?
        {
            return Err(Failure::Refused(quota));
        }
        let row=tx.query_row("INSERT INTO bot_publishes (key,organization,project,item,action,target,state,sha,created_ms)
            VALUES (?1,?2,?3,?4,?5,?6,'intent',?7,?8)
            RETURNING key,item,action,target,state,sha,number,url,created_ms,error",
            params![i.key,i.scope.organization,i.scope.project,i.scope.item,i.action,i.target,i.sha,i.now],super::publish_ledger::read).map_err(|_|DB)?;
        tx.commit().map_err(|_| DB)?;
        Ok(row)
    }
}

#[cfg(test)]
#[path = "publish_verdict_tests.rs"]
mod tests;
