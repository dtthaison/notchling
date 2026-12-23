use crate::disk::clean::Cleaner;
use crate::disk::{self, FreeSpace, Thresholds};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;

pub struct DiskOps {
    data_dir: PathBuf,
    probe: Arc<dyn FreeSpace>,
    cleaner: Option<Arc<Cleaner>>,
}

impl DiskOps {
    pub fn new(data_dir: PathBuf, probe: Arc<dyn FreeSpace>) -> DiskOps {
        DiskOps {
            data_dir,
            probe,
            cleaner: None,
        }
    }

    pub fn with_cleaner(mut self, cleaner: Arc<Cleaner>) -> DiskOps {
        self.cleaner = Some(cleaner);
        self
    }

    pub fn status(&self) -> Value {
        let settings = self.data_dir.join("settings.json");
        disk::status(
            &self.data_dir,
            self.probe.space(&self.data_dir),
            Thresholds::read(&settings),
            disk::max_build_folders(&settings),
        )
    }
}

impl OpGroup for DiskOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DISK_STATUS => Some(OpSpec::AGENT_READ),
            ops::DISK_CLEAN => Some(OpSpec::AGENT_ACTS),
            _ => None,
        }
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DISK_STATUS => Ok(self.status()),
            ops::DISK_CLEAN => self
                .cleaner
                .as_ref()
                .ok_or_else(|| ApiError::internal("Build folders can't be cleaned here."))?
                .clean(caller, args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}
