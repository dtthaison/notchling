use super::{budgets, build, now_ms, perf, procs};
use crate::op_group::OpGroup;
use notchling_engine::cost::CostService;
use notchling_engine::delegate::record_cache;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

pub struct DiagnosticsOps {
    data_dir: PathBuf,
    probe: Arc<dyn procs::Probe>,
    cost: Option<Arc<CostService>>,
}

impl DiagnosticsOps {
    pub fn new(data_dir: PathBuf, probe: Arc<dyn procs::Probe>) -> DiagnosticsOps {
        DiagnosticsOps {
            data_dir,
            probe,
            cost: None,
        }
    }

    pub fn with_cost(mut self, cost: Arc<CostService>) -> DiagnosticsOps {
        self.cost = Some(cost);
        self
    }

    pub fn report(&self, args: &Value) -> Result<Value, ApiError> {
        let mut report = build(
            &self.data_dir,
            now_ms(),
            std::process::id(),
            self.probe.as_ref(),
        );
        report["counters"] = json!({
            "usageKeys": self.cost.as_ref().map(|c| c.keys_held()),
            "recordsParsed": record_cache::parsed_total(),
        });
        if args["check"].as_bool().unwrap_or(false) {
            let limits = match args["budgets"].as_str() {
                Some(text) => budgets::parse(text).map_err(ApiError::bad_request)?,
                None => budgets::built_in(),
            };
            report["check"] = budgets::evaluate(&report, &limits);
        }
        Ok(report)
    }
}

impl OpGroup for DiagnosticsOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DIAGNOSTICS_REPORT | ops::PERF_CHECK => Some(OpSpec::AGENT_READ),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DIAGNOSTICS_REPORT => self.report(args),
            ops::PERF_CHECK => perf::check(&self.data_dir, now_ms(), args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}
