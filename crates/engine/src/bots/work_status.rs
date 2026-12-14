use super::publish::Failure;
use super::publish_ledger::{Intent, ResultRef, Row, Scope};
use super::publish_verdict::send_status;
use super::{BotStore, StoreError};
use crate::github::issues::{IssueStatus, PlanningStatus};
use crate::github::write::{AppClient, Token};
use crate::github::Repo;
use crate::store;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub const CAP: u32 = 40;
pub const QUOTA: &str = "moves";
pub const ACTION: &str = "set_status";
pub const KEY_PREFIX: &str = "work-status:";
pub const IN_PROGRESS: &str = "In progress";
pub const IN_REVIEW: &str = "In review";
pub const BRANCH_PREFIX: &str = "agent/";
pub const EVERY_MS: i64 = 5 * 60_000;
pub const SOON_MS: i64 = 60_000;
pub const PER_TICK: usize = 20;
const SETTINGS_KEY: &str = "bots.work_status:";
const WATCH_KEY: &str = "work_status.watch:";
const DAY_MS: i64 = 86_400_000;
const DB: Failure = Failure::Failed("ledger");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Branch,
    Pull,
}

impl Rule {
    pub fn target(self) -> &'static str {
        match self {
            Rule::Branch => IN_PROGRESS,
            Rule::Pull => IN_REVIEW,
        }
    }
}

pub fn issue_of_branch(name: &str) -> Option<u64> {
    let rest = name.strip_prefix(BRANCH_PREFIX)?;
    let (digits, tail) = rest.split_once('-')?;
    if tail.is_empty() || digits.is_empty() || digits.len() > 9 {
        return None;
    }
    digits
        .bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| digits.parse::<u64>().ok())
        .flatten()
        .filter(|n| *n > 0)
}

pub fn closing_in_body(body: &str) -> Vec<u64> {
    let mut found = Vec::new();
    for line in body.lines() {
        let lower = line.to_ascii_lowercase();
        for keyword in ["closes", "fixes", "resolves"] {
            let mut from = 0;
            while let Some(at) = lower[from..].find(keyword) {
                let start = from + at;
                let end = start + keyword.len();
                from = end;
                let before = lower[..start].chars().next_back();
                if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                    continue;
                }
                let rest = lower[end..].trim_start_matches(':').trim_start();
                let Some(digits) = rest.strip_prefix('#') else {
                    continue;
                };
                let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
                if let Some(n) = digits.parse::<u64>().ok().filter(|n| *n > 0) {
                    if !found.contains(&n) {
                        found.push(n);
                    }
                }
            }
        }
    }
    found
}

fn rank(category: Option<&str>) -> u8 {
    match category {
        None | Some("backlog" | "triage") => 0,
        Some("planned" | "unstarted") => 1,
        Some("in_progress" | "started") => 2,
        Some(_) => 3,
    }
}

pub fn allowed(rule: Rule, status: &IssueStatus) -> bool {
    if !status.open {
        return false;
    }
    let rank = rank(status.category.as_deref());
    match rule {
        Rule::Branch => rank <= 1,
        Rule::Pull => {
            rank <= 1
                || (rank == 2
                    && status
                        .name
                        .as_deref()
                        .is_some_and(|n| n.eq_ignore_ascii_case(IN_PROGRESS)))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    Skip,
    Unavailable,
    Move(PlanningStatus),
}

pub fn plan(rule: Rule, status: &IssueStatus) -> Plan {
    if !allowed(rule, status) {
        return Plan::Skip;
    }
    match status.statuses.iter().find(|s| s.matches(rule.target())) {
        Some(to) => Plan::Move(to.clone()),
        None => Plan::Unavailable,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkWatch {
    #[serde(default)]
    pub branches: BTreeSet<String>,
    #[serde(default)]
    pub pulls: BTreeMap<u64, String>,
    #[serde(default)]
    pub next_ms: i64,
}

impl WorkWatch {
    pub fn from_json(text: &str) -> WorkWatch {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn due(&self, now_ms: i64) -> bool {
        now_ms >= self.next_ms
    }
}

pub fn quota_key(project: &str) -> String {
    format!("work-status:{project}")
}

pub fn ledger_key(repo: &Repo, number: u64, target: &str) -> String {
    format!(
        "{KEY_PREFIX}{}#{number}:{target}",
        repo.full().to_ascii_lowercase()
    )
}

pub struct StatusMove<'a> {
    pub store: &'a BotStore,
    pub app: &'a AppClient,
    pub token: &'a Arc<Token>,
    pub organization: &'a str,
    pub project: &'a str,
    pub repo: &'a Repo,
    pub now: i64,
    pub gate: &'a dyn Fn() -> Result<(), Failure>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub row: Row,
    pub fresh: bool,
}

impl StatusMove<'_> {
    pub fn run(&self, number: u64, issue_id: &str, to: &PlanningStatus) -> Result<Moved, Failure> {
        (self.gate)()?;
        let item = format!("{}#{number}", self.repo.full().to_ascii_lowercase());
        let key = ledger_key(self.repo, number, &to.name);
        let scope = Scope {
            organization: self.organization,
            project: self.project,
            item: &item,
            state: "work_status",
            attempt: 0,
            step: ACTION,
            index: None,
            run: None,
        };
        let intent = Intent {
            key: &key,
            scope,
            action: ACTION,
            target: &to.name,
            sha: None,
            now: self.now,
        };
        let row = self.store.work_intent(intent)?;
        if row.state == "done" {
            return Ok(Moved { row, fresh: false });
        }
        let written = (self.gate)().and_then(|()| {
            send_status(
                self.app,
                self.token,
                json!({"issueId": issue_id, "statusId": to.id}),
            )
        });
        match written {
            Ok(()) => {
                let result = ResultRef {
                    number: Some(number),
                    url: Some(format!(
                        "https://github.com/{}/issues/{number}",
                        self.repo.full()
                    )),
                };
                let row = self
                    .store
                    .publish_finish(&row, self.now, "done", &result, None)
                    .map_err(|_| DB)?;
                Ok(Moved { row, fresh: true })
            }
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
}

impl BotStore {
    pub fn work_status_on(&self, project: &str) -> Result<bool, StoreError> {
        let found = store::meta(&self.lock(), &format!("{SETTINGS_KEY}{project}"))
            .map_err(StoreError::Db)?;
        Ok(found.as_deref() == Some("on"))
    }

    pub fn put_work_status(&self, project: &str, on: bool) -> Result<(), StoreError> {
        let value = if on { "on" } else { "off" };
        store::set_meta(&self.lock(), &format!("{SETTINGS_KEY}{project}"), value)
            .map_err(StoreError::Db)
    }

    pub fn work_watch(&self, repo: &str) -> Result<Option<String>, StoreError> {
        store::meta(
            &self.lock(),
            &format!("{WATCH_KEY}{}", repo.to_ascii_lowercase()),
        )
        .map_err(StoreError::Db)
    }

    pub fn put_work_watch(&self, repo: &str, json: &str) -> Result<(), StoreError> {
        store::set_meta(
            &self.lock(),
            &format!("{WATCH_KEY}{}", repo.to_ascii_lowercase()),
            json,
        )
        .map_err(StoreError::Db)
    }

    pub fn work_moves_today(&self, project: &str, now: i64) -> Result<u32, StoreError> {
        let used: Option<i64> = self
            .lock()
            .query_row(
                "SELECT used FROM bot_quota WHERE who = ?1 AND day = ?2 AND kind = ?3",
                params![quota_key(project), now.div_euclid(DAY_MS), QUOTA],
                |r| r.get(0),
            )
            .optional()?;
        Ok(used.map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX)))
    }

    pub fn work_moves(
        &self,
        project: &str,
        since_ms: i64,
        limit: u32,
    ) -> Result<Vec<Row>, StoreError> {
        let rows = self.publishes(super::publish_ledger::Query {
            organization: None,
            item: None,
            project: Some(project),
            limit,
            before: None,
        })?;
        Ok(rows
            .into_iter()
            .filter(|r| r.key.starts_with(KEY_PREFIX) && r.state == "done" && r.at >= since_ms)
            .collect())
    }

    fn work_intent(&self, i: Intent<'_>) -> Result<Row, Failure> {
        let mut db = self.lock();
        let tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|_| DB)?;
        let old = tx
            .query_row(
                "SELECT key,item,action,target,state,sha,number,url,created_ms,error FROM bot_publishes WHERE key=?1",
                [i.key],
                super::publish_ledger::read,
            )
            .optional()
            .map_err(|_| DB)?;
        if let Some(row) = old {
            if row.target != i.target || row.action != i.action {
                return Err(Failure::Refused("changed_target"));
            }
            return Ok(row);
        }
        if !Self::reserve_quota(&tx, &quota_key(i.scope.project), QUOTA, CAP, i.now)
            .map_err(|_| DB)?
        {
            return Err(Failure::Refused(QUOTA));
        }
        let row = tx
            .query_row(
                "INSERT INTO bot_publishes (key,organization,project,item,action,target,state,sha,created_ms)
                 VALUES (?1,?2,?3,?4,?5,?6,'intent',?7,?8)
                 RETURNING key,item,action,target,state,sha,number,url,created_ms,error",
                params![
                    i.key,
                    i.scope.organization,
                    i.scope.project,
                    i.scope.item,
                    i.action,
                    i.target,
                    i.sha,
                    i.now
                ],
                super::publish_ledger::read,
            )
            .map_err(|_| DB)?;
        tx.commit().map_err(|_| DB)?;
        Ok(row)
    }
}

#[cfg(test)]
#[path = "work_status_tests.rs"]
mod tests;
