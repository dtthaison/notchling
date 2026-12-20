use crate::delivery_train::Train;
use crate::op_group::OpGroup;
use crate::setup_cards::forbidden;
use notchling_engine::delivery::autonomy::Condition;
use notchling_engine::delivery::shadow::{self, Report};
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::sync::Arc;

pub struct DeliveryMergeOps {
    train: Arc<Train>,
}

pub fn named(missing: &[Condition]) -> Vec<Value> {
    missing
        .iter()
        .map(|c| json!({"condition": c.key(), "text": c.title()}))
        .collect()
}

pub fn why(missing: &[Condition]) -> String {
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

    pub fn report(&self) -> Result<Report, ApiError> {
        shadow::report(self.train.data_dir(), None, self.train.now())
            .map_err(|e| ApiError::internal(format!("the shadow record can't be read: {e}")))
    }

    pub fn missing(&self) -> Result<Vec<Condition>, ApiError> {
        Ok(self.train.merge_missing(self.report()?.compared))
    }

    pub fn status(&self) -> Result<Value, ApiError> {
        let report = self.report()?;
        let missing = self.train.merge_missing(report.compared);
        Ok(json!({
            "on": self.train.merge_switch().is_on(),
            "canTurnOn": missing.is_empty(),
            "missing": named(&missing),
            "shadow": report,
        }))
    }

    fn on(&self) -> Result<Value, ApiError> {
        let missing = self.missing()?;
        if !missing.is_empty() {
            return Err(forbidden(
                &format!("The merge switch can't be turned on yet. {}", why(&missing)),
                "conditions_missing",
            ));
        }
        self.train.merge_switch().set(true);
        Ok(json!({"on": true}))
    }

    fn off(&self) -> Result<Value, ApiError> {
        let changed = self.train.merge_switch().set(false);
        Ok(json!({"on": false, "changed": changed}))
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

    fn call(&self, _caller: &Caller, op: &str, _args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_MERGE_STATUS => self.status(),
            ops::DELIVERY_MERGE_OFF => self.off(),
            ops::DELIVERY_MERGE_ON => self.on(),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}
