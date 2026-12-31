use crate::acting_ops::{bad, now_ms};
use crate::inbox_ops::InboxOps;
use crate::layout::Layout;
use crate::op_group::OpGroup;
use notchling_engine::delegate::record::{self, Delegation};
use notchling_engine::delegate::record_cache;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, Source, State};
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use notchling_locale as t;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::Arc;

pub const CARD_PREFIX: &str = "delegate-stuck:";
const CARD_DAYS_MS: i64 = 7 * 86_400_000;
const TEXT_MAX: usize = 16 * 1024;
const LISTED: usize = 50;

pub struct DelegateEscalate {
    inbox: Arc<InboxOps>,
    records: PathBuf,
}

impl DelegateEscalate {
    pub fn new(inbox: Arc<InboxOps>, records: PathBuf) -> DelegateEscalate {
        DelegateEscalate { inbox, records }
    }

    pub fn for_daemon(inbox: Arc<InboxOps>, layout: &Layout) -> DelegateEscalate {
        DelegateEscalate::new(inbox, layout.data_dir.join(record::FOLDER))
    }

    fn text<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, ApiError> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) if s.len() <= TEXT_MAX && !s.contains('\0') => {
                Ok(Some(s.as_str()))
            }
            Some(Value::String(_)) => Err(bad(format!("{key} is too long or has a NUL byte"))),
            Some(_) => Err(bad(format!("{key} is text"))),
        }
    }

    fn escalate(&self, args: &Value) -> Result<Value, ApiError> {
        let folder = Self::text(args, "folder")?
            .filter(|f| !f.trim().is_empty())
            .ok_or_else(|| bad("delegate.escalate takes the folder the job worked in"))?;
        let findings = Self::text(args, "findings")?.unwrap_or_default();
        let rounds = args.get("rounds").and_then(Value::as_u64).unwrap_or(0);
        let needs_person = args
            .get("needsPerson")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let escalated_to = Self::text(args, "escalatedTo")?.filter(|m| !m.is_empty());
        if !needs_person && escalated_to.is_none() {
            return Err(bad(
                "delegate.escalate takes escalatedTo or needsPerson: nothing was escalated",
            ));
        }
        let mut reply = json!({
            "folder": folder,
            "rounds": rounds,
            "escalatedTo": escalated_to,
            "needsPerson": needs_person,
            "raised": false,
        });
        if needs_person {
            let Some(record) = self.stuck_record(folder) else {
                return Ok(reply);
            };
            let kept = record.review.clone().unwrap_or_default();
            let item = stuck_item(
                &record_key(&record),
                folder,
                u64::from(kept.rounds).max(rounds),
                if kept.findings.is_empty() {
                    findings
                } else {
                    &kept.findings
                },
                now_ms(),
            );
            reply["card"] = json!(item.id);
            if !self.inbox.items().iter().any(|i| i.id == item.id) {
                reply["raised"] = json!(true);
                self.inbox.raise(item, None);
            }
        }
        Ok(reply)
    }

    fn stuck_record(&self, folder: &str) -> Option<Delegation> {
        record_cache::read_now(&self.records)
            .list
            .iter()
            .filter(|d| d.folder.as_deref() == Some(folder))
            .filter(|d| d.review.as_ref().is_some_and(|r| r.needs_person))
            .max_by(|a, b| a.started.total_cmp(&b.started))
            .cloned()
    }

    fn status(&self, args: &Value) -> Result<Value, ApiError> {
        let job = Self::text(args, "job")?.filter(|j| !j.is_empty());
        let only_person = args
            .get("needsPerson")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut jobs: Vec<Value> = record_cache::read_now(&self.records)
            .list
            .iter()
            .filter(|d| job.is_none_or(|j| d.session.as_deref() == Some(j)))
            .filter(|d| !only_person || d.review.as_ref().is_some_and(|r| r.needs_person))
            .take(LISTED)
            .map(job_row)
            .collect();
        if job.is_none() && !only_person {
            if let Some(data_dir) = self.records.parent() {
                jobs.extend(
                    crate::disk::queue::read_all(data_dir, &record::pid_alive)
                        .iter()
                        .map(crate::disk::queue::Waiting::row),
                );
            }
        }
        Ok(json!({ "jobs": jobs }))
    }
}

pub fn record_key(record: &Delegation) -> String {
    format!(
        "{}|{}|{}|{}",
        record.parent_session,
        record.session.as_deref().unwrap_or_default(),
        record.folder.as_deref().unwrap_or_default(),
        record.started.to_bits()
    )
}

pub fn stuck_item(
    record: &str,
    folder: &str,
    rounds: u64,
    findings: &str,
    created_ms: i64,
) -> Item {
    let digest = Sha256::digest(record.as_bytes());
    let id: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    Item {
        id: format!("{CARD_PREFIX}{id}"),
        kind: Kind::Notice,
        title: t::inbox::delegate_stuck_title().to_string(),
        detail: t::inbox::delegate_stuck_detail(folder, &rounds.to_string(), findings.trim()),
        source: Source {
            node: None,
            session: None,
            job: None,
        },
        created_ms,
        expires_ms: Some(created_ms + CARD_DAYS_MS),
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_string(),
            primary: false,
        }],
        state: State::Open,
        ..Default::default()
    }
}

fn job_row(d: &Delegation) -> Value {
    let state = match (&d.ended, &d.outcome) {
        (None, _) => "running".to_string(),
        (Some(_), Some(end)) => serde_json::to_value(end)
            .ok()
            .and_then(|v| v.as_str().map(str::to_lowercase))
            .unwrap_or_else(|| "ended".to_string()),
        (Some(_), None) => "ended".to_string(),
    };
    json!({
        "session": d.session,
        "tool": d.tool,
        "model": d.model,
        "folder": d.folder,
        "description": d.description,
        "state": state,
        "review": d.review,
    })
}

impl OpGroup for DelegateEscalate {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELEGATE_ESCALATE => Some(OpSpec::AGENT_ACTS),
            ops::DELEGATE_STATUS => Some(OpSpec::AGENT_READ),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELEGATE_ESCALATE => self.escalate(args),
            ops::DELEGATE_STATUS => self.status(args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "escalate_ops_tests.rs"]
mod tests;
