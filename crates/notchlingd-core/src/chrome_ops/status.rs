use crate::op_group::OpGroup;
use notchling_engine::contract::chrome::status;
use notchling_engine::settings::Settings;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub fn ops(data_dir: &Path) -> Arc<dyn OpGroup> {
    Arc::new(ChromeStatusOps::new(data_dir))
}

pub struct ChromeStatusOps {
    settings: PathBuf,
}

impl ChromeStatusOps {
    pub fn new(data_dir: &Path) -> ChromeStatusOps {
        ChromeStatusOps {
            settings: data_dir.join("settings.json"),
        }
    }

    pub fn report(&self) -> Value {
        let store = Settings::open(&self.settings).ok();
        status(&|key| store.as_ref().and_then(|s| s.get_bool(key)))
    }
}

impl OpGroup for ChromeStatusOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == ops::CHROME_STATUS).then_some(OpSpec::AGENT_READ)
    }

    fn call(&self, _caller: &Caller, op: &str, _args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::CHROME_STATUS => Ok(self.report()),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_report_reads_the_settings_file_it_was_given() {
        let dir = tempfile::tempdir().expect("dir");
        let mut store = Settings::open(&dir.path().join("settings.json")).expect("open");
        store.set("codexUseChrome", json!(true)).expect("set");
        let report = ChromeStatusOps::new(dir.path()).report();
        let codex = report["tools"]
            .as_array()
            .and_then(|tools| tools.iter().find(|t| t["tool"] == "codex"))
            .expect("codex");
        assert_eq!(codex["on"], json!(true));
    }

    #[test]
    fn with_no_settings_file_every_supported_tool_is_off() {
        let dir = tempfile::tempdir().expect("dir");
        let report = ChromeStatusOps::new(dir.path()).report();
        let claude = report["tools"]
            .as_array()
            .and_then(|tools| tools.iter().find(|t| t["tool"] == "claude"))
            .expect("claude");
        assert_eq!(claude["on"], json!(false));
    }
}
