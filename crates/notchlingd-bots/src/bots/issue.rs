use crate::bots_build_ports::{BuildItem, PublishAction, PublishRequest};
use crate::bots_loop::Sweep;
use crate::bots_ops::{bad, refuse, store_error, text_of, BotsOps, UNVERIFIED};
use crate::bots_replay::Spawn;
use crate::inbox_ops::{Responder, Why};
use crate::op_group::OpGroup;
use notchling_engine::bridge::net::crypto::sha256_hex;
use notchling_engine::forge::links;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State as CardState};
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use notchling_locale as t;
use notchling_work::bots::issue_policy::{
    touches_protected, IssueRow, Policy, ALLOWED, CARD, DECLINED, DUPLICATE_MS, PER_DAY,
    QUOTA_KIND, SMALL,
};
use notchling_work::bots::machine::{Detail, State};
use notchling_work::github::Repo;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const QUEUED_LABEL: &str = "notchling:queued";
pub const ID_PREFIX: &str = "issue-queue:";
const BODY_CHARS: usize = 16_000;
const REPRO_CHARS: usize = 8_000;
const USAGE: &str = "bots.issue.open takes {\"title\": text, \"body\": text, \"small\": bool?, \"repro\": text?, \"project\": text?}";

pub const WHY_ASK: &str = "ask";
pub const WHY_PROTECTED: &str = "protected";
pub const WHY_NO_REPRO: &str = "no_repro";
pub const WHY_NOT_SMALL: &str = "not_small";
pub const WHY_UNVERIFIED: &str = "unverified";
pub const WHY_LABEL: &str = "label";
const WHY_POLICY: &str = "policy";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct BotsIssue {
    me: Weak<BotsIssue>,
    bots: Arc<BotsOps>,
    spawn: Spawn,
    raised: Mutex<HashSet<String>>,
}

struct Answer {
    cards: Weak<BotsIssue>,
    repo: String,
    number: u64,
    why: Why,
}

impl Responder for Answer {
    fn answered(&self, _item: &Item, _action: ActionId) -> bool {
        false
    }

    fn answered_by(&self, _item: &Item, action: ActionId, by: &str) -> bool {
        if !matches!(by, "mac" | "phone") {
            return self.why.refuse(t::inbox::refused_mac_only());
        }
        let Some(cards) = self.cards.upgrade() else {
            return self.why.refuse(t::inbox::refused_stopping());
        };
        self.why.done_or(
            cards.answer(&self.repo, self.number, action),
            t::inbox::refused_settled(),
        )
    }

    fn refusal_note(&self) -> Option<String> {
        self.why.take()
    }
}

pub fn card_id(row: &IssueRow) -> String {
    format!("{ID_PREFIX}{}#{}:{}", row.repo, row.number, row.decided_ms)
}

fn why_text(why: &str) -> &'static str {
    match why {
        WHY_PROTECTED => t::bots::issue_why_protected(),
        WHY_NO_REPRO => t::bots::issue_why_no_repro(),
        WHY_NOT_SMALL => t::bots::issue_why_not_small(),
        WHY_UNVERIFIED => t::bots::issue_why_unverified(),
        WHY_LABEL => t::bots::issue_why_label(),
        _ => t::bots::issue_why_ask(),
    }
}

pub fn card_item(row: &IssueRow) -> Item {
    Item {
        id: card_id(row),
        kind: Kind::Notice,
        title: t::bots::issue_card_title().to_string(),
        detail: t::bots::issue_card_detail(
            &row.repo,
            &row.number.to_string(),
            &row.title,
            why_text(&row.why),
        ),
        created_ms: row.decided_ms,
        actions: vec![
            Action {
                id: ActionId::Allow,
                label: t::bots::issue_allow().to_string(),
                primary: true,
            },
            Action {
                id: ActionId::Deny,
                label: t::bots::issue_deny().to_string(),
                primary: false,
            },
        ],
        state: CardState::Open,
        open: Some(json!({"url": links::issue_page(&row.repo, row.number)})),
        ..Default::default()
    }
}

fn text_limited<'a>(args: &'a Value, key: &str, max: usize) -> Result<Option<&'a str>, ApiError> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let text = text.trim();
            if text.chars().count() > max {
                return Err(bad(&format!("{key} is too long.")).with_reason("too_long"));
            }
            Ok((!text.is_empty()).then_some(text))
        }
        Some(_) => Err(bad(USAGE)),
    }
}

impl BotsIssue {
    pub fn new(bots: Arc<BotsOps>, spawn: Spawn) -> Arc<BotsIssue> {
        Arc::new_cyclic(|me| BotsIssue {
            me: me.clone(),
            bots,
            spawn,
            raised: Mutex::new(HashSet::new()),
        })
    }

    fn project_of(&self, caller: &Caller, args: &Value) -> Result<String, ApiError> {
        if let Some(project) = text_of(args, "project") {
            self.bots.visible(caller, project)?;
            let known = self
                .bots
                .store
                .list_instances(Some(project), None)
                .map_err(store_error)?;
            if known.is_empty() {
                return Err(bad("There is no such project.").with_reason("no_project"));
            }
            return Ok(project.to_string());
        }
        let mut seen: Vec<String> = Vec::new();
        for i in self
            .bots
            .store
            .list_instances(None, None)
            .map_err(store_error)?
        {
            if !seen.contains(&i.project) && self.bots.sees(caller, &i.project)? {
                seen.push(i.project);
            }
        }
        match seen.as_slice() {
            [only] => Ok(only.clone()),
            _ => Err(bad("Say which project with project.").with_reason("no_project")),
        }
    }

    fn request(&self, row: &IssueRow, action: PublishAction) -> PublishRequest {
        PublishRequest {
            item: BuildItem {
                organization: row.organization.clone(),
                project: row.project.clone(),
                item: item_id(&row.project, &row.title),
                run: None,
            },
            repo: row.repo.clone(),
            state: State::Proposed,
            attempt: 1,
            step: Detail::Publishing,
            ordinal: None,
            action,
        }
    }

    fn label(&self, row: &IssueRow) -> Result<(), &'static str> {
        let publisher = self.bots.publisher.get().ok_or("no_publisher")?;
        publisher
            .publish(self.request(
                row,
                PublishAction::Label {
                    number: row.number,
                    label: QUEUED_LABEL.to_string(),
                },
            ))
            .map(|_| ())
            .map_err(|failure| failure.reason)
    }

    fn raise(&self, row: &IssueRow) {
        let Some(inbox) = self.bots.inbox.get() else {
            return;
        };
        let item = card_item(row);
        if !lock(&self.raised).insert(item.id.clone()) {
            return;
        }
        let responder = Arc::new(Answer {
            cards: self.me.clone(),
            repo: row.repo.clone(),
            number: row.number,
            why: Why::default(),
        });
        inbox.raise(item, Some(responder));
    }

    fn answer(&self, repo: &str, number: u64, action: ActionId) -> bool {
        let now = self.bots.now();
        match action {
            ActionId::Allow => {
                let Ok(true) = self
                    .bots
                    .store
                    .decide_issue(repo, number, CARD, ALLOWED, now)
                else {
                    return false;
                };
                let me = self.me.clone();
                let repo = repo.to_string();
                (self.spawn)(Box::new(move || {
                    if let Some(cards) = me.upgrade() {
                        cards.apply_allowed(&repo, number);
                    }
                }));
                true
            }
            ActionId::Deny => matches!(
                self.bots
                    .store
                    .decide_issue(repo, number, CARD, DECLINED, now),
                Ok(true)
            ),
            _ => false,
        }
    }

    fn apply_allowed(&self, repo: &str, number: u64) {
        let Ok(Some(row)) = self.bots.store.issue_row(repo, number) else {
            return;
        };
        if self.label(&row).is_err() {
            let _ = self.bots.store.set_issue_why(repo, number, WHY_LABEL);
            let _ = self
                .bots
                .store
                .decide_issue(repo, number, ALLOWED, CARD, self.bots.now());
        }
    }

    pub fn adopt(&self) {
        let Ok(rows) = self.bots.store.pending_issue_cards() else {
            return;
        };
        for row in rows {
            self.raise(&row);
        }
    }

    fn open(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        self.bots.gate()?;
        let title = text_limited(args, "title", 256)?.ok_or_else(|| bad(USAGE))?;
        let body = text_limited(args, "body", BODY_CHARS)?.ok_or_else(|| bad(USAGE))?;
        let repro = text_limited(args, "repro", REPRO_CHARS)?;
        let small = match args.get("small") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return Err(bad(USAGE)),
        };
        let project = self.project_of(caller, args)?;
        let store = &self.bots.store;
        let policy = store.issue_policy(&project).map_err(store_error)?;
        if policy == Policy::Off {
            return Err(refuse(
                "Issues from agents are off for this project.",
                "policy_off",
            ));
        }
        let mapped = store
            .project_repo(&project)
            .map_err(store_error)?
            .ok_or_else(|| bad("The project has no repository.").with_reason("no_repo"))?;
        let repo = Repo::parse(&mapped.repo)
            .map_err(|_| bad("The project has no repository.").with_reason("no_repo"))?;
        let now = self.bots.now();
        if store
            .issue_is_duplicate(&project, title, now - DUPLICATE_MS)
            .map_err(store_error)?
        {
            return Err(refuse("An issue with that title was opened.", "duplicate"));
        }
        if !store
            .take_quota(&project, QUOTA_KIND, PER_DAY, now)
            .map_err(store_error)?
        {
            return Err(refuse(
                "This project has its issues for today.",
                "daily_limit",
            ));
        }
        let filer = self.bots.caller_key(caller);
        let organization = self
            .bots
            .store
            .list_instances(Some(&project), None)
            .map_err(store_error)?
            .first()
            .map(|i| i.organization.clone())
            .unwrap_or_default();
        let mut full = body.to_string();
        if let Some(repro) = repro {
            full.push_str("\n\n");
            full.push_str(t::bots::issue_repro_heading());
            full.push_str("\n\n");
            full.push_str(repro);
        }
        let mut row = IssueRow {
            repo: repo.full(),
            number: 0,
            organization,
            project: project.clone(),
            title: title.to_string(),
            filer: filer.clone(),
            decision: CARD.to_string(),
            why: WHY_ASK.to_string(),
            created_ms: now,
            decided_ms: now,
        };
        let publisher = self
            .bots
            .publisher
            .get()
            .ok_or_else(|| refuse("Nothing can publish now.", "no_publisher"))?;
        let done = publisher
            .publish(self.request(
                &row,
                PublishAction::Issue {
                    title: title.to_string(),
                    body: full,
                },
            ))
            .map_err(|failure| refuse("The issue could not be opened.", failure.reason))?;
        row.number = done
            .number
            .ok_or_else(|| ApiError::internal("no issue number"))?;
        let protected = touches_protected(&[title, body, repro.unwrap_or_default()]);
        let (decision, why) = if policy != Policy::Small {
            (CARD, WHY_ASK)
        } else if protected {
            (CARD, WHY_PROTECTED)
        } else if !small {
            (CARD, WHY_NOT_SMALL)
        } else if repro.is_none() {
            (CARD, WHY_NO_REPRO)
        } else if filer == UNVERIFIED {
            (CARD, WHY_UNVERIFIED)
        } else {
            (SMALL, WHY_POLICY)
        };
        row.decision = decision.to_string();
        row.why = why.to_string();
        store.note_issue(&row).map_err(store_error)?;
        let mut queued = false;
        if decision == SMALL {
            if self.label(&row).is_ok() {
                queued = true;
            } else {
                let _ = store.set_issue_why(&row.repo, row.number, WHY_LABEL);
                let _ = store.decide_issue(&row.repo, row.number, SMALL, CARD, self.bots.now());
            }
        }
        if !queued {
            if let Ok(Some(current)) = store.issue_row(&row.repo, row.number) {
                self.raise(&current);
            }
        }
        let why = if queued {
            WHY_POLICY.to_string()
        } else {
            store
                .issue_row(&row.repo, row.number)
                .map_err(store_error)?
                .map_or(row.why, |current| current.why)
        };
        Ok(json!({
            "project": project, "repo": row.repo, "number": row.number, "url": done.url,
            "policy": policy.as_str(), "queued": queued,
            "decision": if queued { SMALL } else { CARD }, "why": why,
        }))
    }
}

pub fn item_id(project: &str, title: &str) -> String {
    let key = notchling_work::bots::issue_policy::title_key(title);
    let sha = sha256_hex(format!("{project}\n{key}").as_bytes());
    format!("issue-{}", &sha[..24])
}

impl Sweep for BotsIssue {
    fn sweep(&self, _now_ms: i64) {
        self.adopt();
    }
}

impl OpGroup for BotsIssue {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == ops::BOTS_ISSUE_OPEN).then_some(OpSpec::AGENT_ACTS)
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::BOTS_ISSUE_OPEN => self.open(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "issue_tests.rs"]
mod tests;
