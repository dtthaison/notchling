use crate::delivery_ops::{bad_value, DeliveryOps};
use crate::delivery_propose::{refused, FilePull, Proposer};
use crate::op_group::OpGroup;
use notchling_engine::delivery::train::quarantine::{describe, expired, parse, remove, render};
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec};
use serde_json::{json, Value};
use std::sync::Arc;

pub const REASON_CHARS: usize = 200;
pub const TEST_CHARS: usize = 300;
pub const REMOVE_PREFIX: &str = "agent/delivery-unquarantine-";

pub struct DeliveryQuarantine {
    ops: Arc<DeliveryOps>,
    proposer: Arc<dyn Proposer>,
}

fn plain(args: &Value, name: &str, max: usize) -> Result<String, ApiError> {
    let text = args
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if text.is_empty() {
        return Err(bad_value(format!("{name} is needed")));
    }
    if text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(bad_value(format!(
            "{name} is plain text of at most {max} characters"
        )));
    }
    Ok(text.to_string())
}

fn unreadable(why: &str) -> ApiError {
    ApiError::new(ErrorCode::Failed, why.to_string()).with_reason("unreadable")
}

impl DeliveryQuarantine {
    pub fn new(ops: Arc<DeliveryOps>, proposer: Arc<dyn Proposer>) -> Arc<DeliveryQuarantine> {
        Arc::new(DeliveryQuarantine { ops, proposer })
    }

    pub fn list(&self, args: &Value) -> Result<Value, ApiError> {
        let read = self.ops.quarantine_read(args)?;
        let now = self.ops.now();
        let (state, problem, entries) = match read.text.as_deref() {
            None => ("missing", None, Vec::new()),
            Some(text) => match parse(text) {
                Ok(entries) => ("valid", None, entries),
                Err(refusal) => ("broken", Some(describe(&refusal)), Vec::new()),
            },
        };
        let ended = expired(&entries, now);
        let rows: Vec<Value> = entries
            .iter()
            .map(|entry| {
                let mut row = serde_json::to_value(entry).unwrap_or(Value::Null);
                if let Some(map) = row.as_object_mut() {
                    let over = ended.iter().any(|e| std::ptr::eq(*e, entry));
                    map.insert("expired".into(), json!(over));
                }
                row
            })
            .collect();
        Ok(json!({
            "project": read.repo.full(),
            "branch": read.branch,
            "path": read.path,
            "state": state,
            "problem": problem,
            "max": read.limits.max,
            "days": read.limits.days,
            "entries": rows,
            "source": read.checks.sources.flaky,
            "flaky": read.checks.flaky.unwrap_or_default(),
        }))
    }

    pub fn propose(&self, args: &Value) -> Result<Value, ApiError> {
        let test = plain(args, "test", TEST_CHARS)?;
        let reason = plain(args, "reason", REASON_CHARS)?;
        let read = self.ops.quarantine_read(args)?;
        let Some(text) = read.text.as_deref() else {
            return Err(ApiError::bad_request(format!(
                "The project has no {} on its default branch.",
                read.path
            ))
            .with_reason("not_found"));
        };
        let entries = parse(text).map_err(|refusal| unreadable(&describe(&refusal)))?;
        if !entries.iter().any(|entry| entry.test == test) {
            return Err(
                ApiError::bad_request(format!("{test} is not in the quarantine."))
                    .with_reason("not_found"),
            );
        }
        let left = remove(&entries, std::slice::from_ref(&test));
        let file = FilePull {
            path: read.path.clone(),
            prefix: REMOVE_PREFIX,
            title: format!("Quarantine: remove {test}"),
            body: format!(
                "Takes `{test}` out of `{}`, so its job runs it again.\n\nReason: {reason}\n",
                read.path
            ),
            content: render(&left),
        };
        let project = self.ops.project_name(&read.repo);
        let opened = self
            .proposer
            .open_file(project.as_deref(), &read.repo, &file)
            .map_err(|failure| refused(&failure))?;
        Ok(json!({
            "project": read.repo.full(),
            "pull": {
                "number": opened.number,
                "url": opened.url,
                "branch": opened.branch,
                "base": opened.base,
            },
            "removed": [test],
            "reason": reason,
        }))
    }
}

impl OpGroup for DeliveryQuarantine {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELIVERY_QUARANTINE_LIST => Some(OpSpec::AGENT_READ),
            ops::DELIVERY_QUARANTINE_PROPOSE => Some(OpSpec::AGENT_ACTS),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_QUARANTINE_LIST => self.list(args),
            ops::DELIVERY_QUARANTINE_PROPOSE => self.propose(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "delivery_quarantine_tests.rs"]
mod delivery_quarantine_tests;
