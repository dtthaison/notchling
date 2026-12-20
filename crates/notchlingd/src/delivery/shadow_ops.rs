use crate::delivery_ops::{bad_value, project_arg};
use crate::delivery_train::Train;
use crate::op_group::OpGroup;
use notchling_engine::delivery::shadow;
use notchling_engine::github::Repo;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::sync::Arc;

pub const HINT: &str = "Nothing is recorded yet. While the daemon runs with the project's GitHub App set up, it records each open pull request once every ten minutes.";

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
        let report = shadow::report(self.train.data_dir(), project.as_deref(), self.train.now())
            .map_err(|e| ApiError::internal(format!("the shadow record can't be read: {e}")))?;
        let empty = report.counts.seen == 0;
        let mut reply = serde_json::to_value(&report).unwrap_or(Value::Null);
        if let (true, Some(map)) = (empty, reply.as_object_mut()) {
            map.insert("hint".into(), json!(HINT));
        }
        Ok(reply)
    }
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
