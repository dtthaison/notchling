use crate::delivery_ops::{bad_value, no_project, project_arg};
use crate::delivery_train::Train;
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use notchling_work::delivery::budget::{self, Admit, Origin};
use notchling_work::github::Repo;
use serde_json::{json, Value};
use std::sync::Arc;

pub struct DeliveryBudgetOps {
    train: Arc<Train>,
}

impl DeliveryBudgetOps {
    pub fn new(train: Arc<Train>) -> Arc<DeliveryBudgetOps> {
        Arc::new(DeliveryBudgetOps { train })
    }

    fn project_of(&self, args: &Value) -> Result<Repo, ApiError> {
        let text = project_arg(args)?.ok_or_else(no_project)?;
        let repo = Repo::parse(&text)
            .map_err(|_| bad_value("project is text, like owner/repo".into()))?;
        if !self.train.repos().contains(&repo) {
            return Err(bad_value(format!(
                "{} is not one of your projects",
                repo.full()
            )));
        }
        Ok(repo)
    }

    pub fn status(&self, args: &Value) -> Result<Value, ApiError> {
        let repo = self.project_of(args)?;
        let project = repo.full();
        let config = self
            .train
            .config(&repo)
            .map_err(|e| ApiError::internal(format!("the budget can't be read: {e}")))?;
        let now = self.train.now();
        let uses = self.train.spend(&project);
        let limited = !config.budget.limits_nothing();
        let readable = uses.is_some();
        let standing = budget::standing(&config.budget, uses.as_deref().unwrap_or(&[]), now);
        let held = budget::held(&config.budget, uses.as_deref(), now);
        let autonomous = matches!(budget::admit(&standing, Origin::Autonomous), Admit::Wait(_));
        Ok(json!({
            "project": project,
            "budget": config.budget,
            "limited": limited,
            "readable": readable,
            "totals": standing.totals,
            "spent": standing.spent,
            "held": held,
            "autonomousWaits": autonomous,
            "manualWarns": standing.spent.is_some(),
        }))
    }
}

impl OpGroup for DeliveryBudgetOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELIVERY_BUDGET_GET => Some(OpSpec::AGENT_READ),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_BUDGET_GET => self.status(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "budget_ops_tests.rs"]
mod tests;
