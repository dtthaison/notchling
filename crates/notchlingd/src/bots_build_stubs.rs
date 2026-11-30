use std::sync::Arc;

use notchling_engine::cluster::wire::OriginTier;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec, Tier};
use serde_json::Value;

use crate::op_group::OpGroup;
use crate::switches::SwitchFlag;

const SPECS: &[(&str, OpSpec)] = &[
    (ops::BOTS_PUBLISHES, OpSpec::AGENT_READ),
    (ops::BOTS_PUBLISH_PROBE, OpSpec::APP),
    (ops::BOTS_CHECKS, OpSpec::AGENT_READ),
    (ops::BOTS_CHECKS_PROBE, OpSpec::APP),
    (ops::BOTS_MARKS, OpSpec::AGENT_READ),
    (ops::BOTS_MARK_SET, OpSpec::AGENT_ACTS),
    (ops::BOTS_PLACEMENT, OpSpec::AGENT_READ),
    (ops::BOTS_GRANT_REQUEST, OpSpec::AGENT_ACTS),
    (ops::WORK_PROOF, OpSpec::AGENT_READ),
    (ops::WORK_COST, OpSpec::AGENT_READ),
    (ops::BOTS_COST, OpSpec::AGENT_READ),
    (ops::BOTS_REPLAY, OpSpec::AGENT_ACTS),
    (ops::BOTS_REPLAYS, OpSpec::AGENT_READ),
];

pub(crate) struct Stubs {
    switch: Arc<SwitchFlag>,
}

impl Stubs {
    pub(crate) fn new(switch: Arc<SwitchFlag>) -> Self {
        Self { switch }
    }
}

pub(crate) fn not_built(op: &str) -> ApiError {
    ApiError::new(
        ErrorCode::Unavailable,
        format!("{op} is not available yet."),
    )
    .with_reason("not_built")
}

pub(crate) fn node_call(op: &str, tier: OriginTier) -> Option<Result<Value, ApiError>> {
    if !matches!(op, ops::CLUSTER_JOB_FILES | ops::WORKSPACE_REMOVE) {
        return None;
    }
    Some(Err(if tier == OriginTier::Node {
        not_built(op)
    } else {
        crate::acting_ops::forbidden("Only a cluster node may call this.")
            .with_reason("internal_op")
    }))
}

impl OpGroup for Stubs {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        SPECS
            .iter()
            .find(|(name, _)| *name == op)
            .map(|(_, spec)| *spec)
    }

    fn call(&self, _caller: &Caller, op: &str, _args: &Value) -> Result<Value, ApiError> {
        if self
            .spec(op)
            .is_some_and(|spec| spec.acts || spec.tier == Tier::App)
        {
            self.switch.check()?;
        }
        Err(not_built(op))
    }
}

#[cfg(test)]
#[path = "bots_build_stub_tests.rs"]
mod tests;
