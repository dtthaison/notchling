use crate::disk::{self, FreeSpace, Thresholds};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

pub struct DiskOps {
    data_dir: PathBuf,
    probe: Arc<dyn FreeSpace>,
}

impl DiskOps {
    pub fn new(data_dir: PathBuf, probe: Arc<dyn FreeSpace>) -> DiskOps {
        DiskOps { data_dir, probe }
    }

    pub fn status(&self) -> Value {
        let thresholds = Thresholds::read(&self.data_dir.join("settings.json"));
        disk::status(&self.data_dir, self.probe.space(&self.data_dir), thresholds)
    }
}

impl OpGroup for DiskOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == ops::DISK_STATUS).then_some(OpSpec::AGENT_READ)
    }

    fn call(&self, _caller: &Caller, op: &str, _args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DISK_STATUS => Ok(self.status()),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}
