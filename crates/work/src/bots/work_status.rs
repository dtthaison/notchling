use super::publish::Failure;
use super::publish_ledger::{Intent, ResultRef, Row, Scope};
use super::publish_verdict::send_status;
use super::{BotStore, StoreError};
use crate::github::issues::{IssueStatus, PlanningStatus};
use crate::github::write::{AppClient, Token};
use crate::github::Repo;
use notchling_engine::store;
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
pub const MAX_CLOSING: usize = 20;
pub const MAX_FAILS: u32 = 5;
pub const BACKOFF_FIRST_MS: i64 = 5 * 60_000;
pub const BACKOFF_MAX_MS: i64 = 6 * 3_600_000;
pub const LIST_BACKOFF_FIRST_MS: i64 = 60_000;
pub const LIST_BACKOFF_MAX_MS: i64 = 3_600_000;
pub const LIST_NOTICE_AFTER: u32 = 5;
pub const UNAVAILABLE_BLOCK_AFTER: u32 = 3;
const MAX_DIGITS: usize = 9;
const SETTINGS_KEY: &str = "bots.work_status:";
const GENERATION_KEY: &str = "bots.work_status_generation:";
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

fn without_quoted(body: &str) -> String {
    let mut text = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find("<!--") {
        text.push_str(&rest[..at]);
        text.push('\n');
        rest = match rest[at + 4..].find("-->") {
            Some(end) => &rest[at + 4 + end + 3..],
            None => "",
        };
    }
    text.push_str(rest);
    let mut kept = String::with_capacity(text.len());
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(open) = fence {
            if trimmed.starts_with(open) {
                fence = None;
            }
            continue;
        }
        if line.starts_with("    ") || line.starts_with('\t') {
            continue;
        }
        if let Some(mark) = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m)) {
            fence = Some(mark);
            continue;
        }
        if trimmed.starts_with('>') {
            continue;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    kept
}

pub fn closing_in_body(body: &str) -> Vec<u64> {
    let mut found = Vec::new();
    for line in without_quoted(body).lines() {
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
                if digits.len() > MAX_DIGITS {
                    continue;
                }
                if let Some(n) = digits.parse::<u64>().ok().filter(|n| *n > 0) {
                    if !found.contains(&n) && found.len() < MAX_CLOSING {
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fail {
    pub count: u32,
    pub next_ms: i64,
}

pub fn item_key(rule: Rule, number: u64) -> String {
    format!("{}#{number}", rule.target())
}

pub fn list_backoff_ms(count: u32) -> i64 {
    LIST_BACKOFF_FIRST_MS
        .saturating_mul(1i64 << count.saturating_sub(1).min(20))
        .min(LIST_BACKOFF_MAX_MS)
}

pub fn backoff_ms(count: u32) -> i64 {
    let doubled = BACKOFF_FIRST_MS.saturating_mul(1i64 << count.saturating_sub(1).min(20));
    doubled.min(BACKOFF_MAX_MS)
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
    #[serde(default)]
    pub seeded: bool,
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub fails: BTreeMap<String, Fail>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<Hold>,
    #[serde(default)]
    pub unavailable: u32,
    #[serde(default)]
    pub list_fails: u32,
    #[serde(default)]
    pub step_fails: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    Permission,
    NoApp,
    Credentials,
}

impl Held {
    pub fn name(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::NoApp => "no_app",
            Self::Credentials => "credentials",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hold {
    pub kind: Held,
    pub app: String,
    pub since_ms: i64,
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

    pub fn waiting(&self, key: &str, now_ms: i64) -> bool {
        self.fails.get(key).is_some_and(|f| now_ms < f.next_ms)
    }

    pub fn failed(&mut self, key: &str, now_ms: i64) -> bool {
        let count = self.fails.get(key).map_or(0, |f| f.count) + 1;
        if count >= MAX_FAILS {
            self.fails.remove(key);
            return true;
        }
        self.fails.insert(
            key.to_string(),
            Fail {
                count,
                next_ms: now_ms.saturating_add(backoff_ms(count)),
            },
        );
        false
    }

    pub fn recovered(&mut self, key: &str) {
        self.fails.remove(key);
    }

    pub fn holds(&self, app: &str, now_ms: i64) -> bool {
        self.hold.as_ref().is_some_and(|hold| {
            hold.app == app && now_ms < hold.since_ms.saturating_add(BACKOFF_MAX_MS)
        })
    }

    pub fn hold_for(&mut self, kind: Held, app: String, now_ms: i64) {
        self.hold = Some(Hold {
            kind,
            app,
            since_ms: now_ms,
        });
    }
}

pub fn quota_key(project: &str) -> String {
    format!("work-status:{project}")
}

pub fn ledger_key(repo: &Repo, number: u64, target: &str) -> String {
    format!(
        "{KEY_PREFIX}{}#{number}:{}",
        repo.full().to_ascii_lowercase(),
        target.to_ascii_lowercase()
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Intended {
    pub row: Row,
    pub charged: bool,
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
        let Intended { row, charged } = self.store.work_intent(intent)?;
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
                if charged {
                    self.store
                        .work_refund(self.project, self.now)
                        .map_err(|_| DB)?;
                }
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
        let was = self.work_status_on(project)?;
        let value = if on { "on" } else { "off" };
        store::set_meta(&self.lock(), &format!("{SETTINGS_KEY}{project}"), value)
            .map_err(StoreError::Db)?;
        if on && !was {
            let next = self.work_status_generation(project)?.saturating_add(1);
            store::set_meta(
                &self.lock(),
                &format!("{GENERATION_KEY}{project}"),
                &next.to_string(),
            )
            .map_err(StoreError::Db)?;
        }
        Ok(())
    }

    pub fn work_status_generation(&self, project: &str) -> Result<u64, StoreError> {
        let found = store::meta(&self.lock(), &format!("{GENERATION_KEY}{project}"))
            .map_err(StoreError::Db)?;
        Ok(found.and_then(|v| v.parse().ok()).unwrap_or(0))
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
        let db = self.lock();
        let mut stmt = db.prepare(
            "SELECT key,item,action,target,state,sha,number,url,created_ms,error FROM bot_publishes
             WHERE project=?1 AND substr(key,1,?2)=?3 AND state='done' AND created_ms>=?4
             ORDER BY created_ms DESC, key DESC LIMIT ?5",
        )?;
        let rows = stmt.query_map(
            params![
                project,
                KEY_PREFIX.len() as i64,
                KEY_PREFIX,
                since_ms,
                limit.clamp(1, 201)
            ],
            super::publish_ledger::read,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn work_refund(&self, project: &str, now: i64) -> Result<(), StoreError> {
        self.lock().execute(
            "UPDATE bot_quota SET used = MAX(used - 1, 0) WHERE who = ?1 AND day = ?2 AND kind = ?3",
            params![quota_key(project), now.div_euclid(DAY_MS), QUOTA],
        )?;
        Ok(())
    }

    pub fn work_settle(
        &self,
        repo: &Repo,
        number: u64,
        target: &str,
        now: i64,
    ) -> Result<bool, StoreError> {
        let url = format!("https://github.com/{}/issues/{number}", repo.full());
        let changed = self.lock().execute(
            "UPDATE bot_publishes SET state='done', number=?2, url=?3, error=NULL, done_ms=?4
             WHERE key=?1 AND state='intent'",
            params![ledger_key(repo, number, target), number as i64, url, now],
        )?;
        Ok(changed > 0)
    }

    pub fn work_intent(&self, i: Intent<'_>) -> Result<Intended, Failure> {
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
            if !row.target.eq_ignore_ascii_case(i.target) || row.action != i.action {
                return Err(Failure::Refused("changed_target"));
            }
            if row.state != "failed" {
                return Ok(Intended {
                    row,
                    charged: false,
                });
            }
            if !Self::reserve_quota(&tx, &quota_key(i.scope.project), QUOTA, CAP, i.now)
                .map_err(|_| DB)?
            {
                return Err(Failure::Refused(QUOTA));
            }
            let row = tx
                .query_row(
                    "UPDATE bot_publishes SET state='intent', error=NULL, done_ms=NULL WHERE key=?1
                     RETURNING key,item,action,target,state,sha,number,url,created_ms,error",
                    [i.key],
                    super::publish_ledger::read,
                )
                .map_err(|_| DB)?;
            tx.commit().map_err(|_| DB)?;
            return Ok(Intended { row, charged: true });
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
        Ok(Intended { row, charged: true })
    }
}

#[cfg(test)]
#[path = "work_status_tests.rs"]
mod tests;
