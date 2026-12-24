use crate::delivery_ops::{bad_value, project_arg};
use crate::delivery_train::Train;
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use notchling_work::delivery::shadow;
use notchling_work::github::Repo;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::Arc;

pub const HINT: &str = "Nothing is recorded yet. While the daemon runs with the bots and the Secret Vault on, it reads each project that has a delivery file and a GitHub App once every ten minutes and records its open pull requests that are not drafts.";

pub struct DeliveryShadowOps {
    train: Arc<Train>,
}

impl DeliveryShadowOps {
    pub fn new(train: Arc<Train>) -> Arc<DeliveryShadowOps> {
        Arc::new(DeliveryShadowOps { train })
    }

    fn resolve(&self, name: &str) -> Result<String, ApiError> {
        Repo::parse(name)
            .ok()
            .or_else(|| {
                self.train
                    .projects()
                    .into_iter()
                    .find(|(project, _)| project == name)
                    .and_then(|(_, repo)| Repo::parse(&repo).ok())
            })
            .map(|repo| repo.full())
            .ok_or_else(|| bad_value(format!("{name} is not a project Notchling knows")))
    }

    pub fn shadow(&self, args: &Value) -> Result<Value, ApiError> {
        let project = match project_arg(args)? {
            Some(name) => Some(self.resolve(&name)?),
            None => None,
        };
        let unread =
            |e: String| ApiError::internal(format!("the shadow record can't be read: {e}"));
        let now = self.train.now();
        let report =
            shadow::report(self.train.data_dir(), project.as_deref(), now).map_err(unread)?;
        let rows = shadow::entries(self.train.data_dir(), project.as_deref()).map_err(unread)?;
        let empty = report.counts.seen == 0;
        let mut reply = serde_json::to_value(&report).unwrap_or(Value::Null);
        if let Some(map) = reply.as_object_mut() {
            let last = self.train.shadow_pass_of(project.as_deref());
            let last = last.map(|(project, pass)| {
                json!({
                    "project": project, "at": pass.at,
                    "complete": pass.complete, "error": pass.error,
                })
            });
            map.insert("now".into(), json!(now));
            map.insert("lastPass".into(), json!(last));
            map.insert("pending".into(), pending(&rows));
            map.insert("reviews".into(), reviews(&rows));
            if empty {
                map.insert("hint".into(), json!(HINT));
            }
        }
        Ok(reply)
    }
}

fn pending(rows: &[shadow::Entry]) -> Value {
    let waiting: Vec<&shadow::Entry> = rows
        .iter()
        .filter(|row| row.end == shadow::End::Open && !row.pending.is_empty())
        .collect();
    let items: BTreeSet<&str> = waiting
        .iter()
        .flat_map(|row| row.pending.iter().map(|item| item.title()))
        .collect();
    json!({"pulls": waiting.len(), "items": items})
}

fn reviews(rows: &[shadow::Entry]) -> Value {
    rows.iter()
        .filter(|row| row.end == shadow::End::Open)
        .map(|row| {
            json!({
                "project": row.project, "pull": row.pull, "head": row.head,
                "reviewer": row.review.reviewer, "author": row.review.author,
                "why": row.review.why,
            })
        })
        .collect()
}

impl OpGroup for DeliveryShadowOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELIVERY_SHADOW => Some(OpSpec::AGENT_READ),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_SHADOW => self.shadow(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}
