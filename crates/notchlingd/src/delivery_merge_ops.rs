use crate::delivery_ops::{no_project, project_arg};
use crate::delivery_train::Train;
use crate::op_group::OpGroup;
use crate::setup_cards::forbidden;
use notchling_engine::delivery::shadow::{Need, Report};
use notchling_engine::github::Repo;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::sync::Arc;

pub struct DeliveryMergeOps {
    train: Arc<Train>,
}

pub fn named(missing: &[Need]) -> Vec<Value> {
    missing
        .iter()
        .map(|c| json!({"condition": c.key(), "text": c.title()}))
        .collect()
}

pub fn why(missing: &[Need]) -> String {
    missing
        .iter()
        .map(|c| c.title())
        .collect::<Vec<_>>()
        .join(" ")
}

impl DeliveryMergeOps {
    pub fn new(train: Arc<Train>) -> Arc<DeliveryMergeOps> {
        Arc::new(DeliveryMergeOps { train })
    }

    pub fn project_of(&self, args: &Value) -> Result<String, ApiError> {
        let text = project_arg(args)?.ok_or_else(no_project)?;
        let repo = Repo::parse(&text).map_err(|_| {
            crate::delivery_ops::bad_value("project is text, like owner/repo".into())
        })?;
        if !self.train.repos().contains(&repo) {
            return Err(crate::delivery_ops::bad_value(format!(
                "{} is not one of your projects",
                repo.full()
            )));
        }
        Ok(repo.full())
    }

    pub fn state(&self, project: &str) -> Result<(Report, Vec<Need>), ApiError> {
        self.train
            .merge_state(project)
            .map_err(|e| ApiError::internal(format!("the shadow record can't be read: {e}")))
    }

    pub fn missing(&self, project: &str) -> Result<Vec<Need>, ApiError> {
        Ok(self.state(project)?.1)
    }

    pub fn status(&self, args: &Value) -> Result<Value, ApiError> {
        let project = self.project_of(args)?;
        let (report, missing) = self.state(&project)?;
        Ok(json!({
            "project": project,
            "on": self.train.merge_switch(&project).is_on(),
            "canTurnOn": missing.is_empty(),
            "missing": named(&missing),
            "shadow": report,
        }))
    }

    fn on(&self, args: &Value) -> Result<Value, ApiError> {
        let project = self.project_of(args)?;
        let missing = self.missing(&project)?;
        if !missing.is_empty() {
            return Err(forbidden(
                &format!("The merge switch can't be turned on yet. {}", why(&missing)),
                "conditions_missing",
            ));
        }
        self.train.merge_switch(&project).set(true);
        Ok(json!({"project": project, "on": true}))
    }

    fn off(&self, args: &Value) -> Result<Value, ApiError> {
        let project = self.project_of(args)?;
        let changed = self.train.merge_switch(&project).set(false);
        Ok(json!({"project": project, "on": false, "changed": changed}))
    }
}

impl OpGroup for DeliveryMergeOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELIVERY_MERGE_STATUS => Some(OpSpec::AGENT_READ),
            ops::DELIVERY_MERGE_OFF => Some(OpSpec::AGENT_ACTS),
            ops::DELIVERY_MERGE_ON => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_MERGE_STATUS => self.status(args),
            ops::DELIVERY_MERGE_OFF => self.off(args),
            ops::DELIVERY_MERGE_ON => self.on(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}
