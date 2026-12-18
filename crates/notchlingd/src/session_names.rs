use crate::layout::Layout;
use crate::op_group::OpGroup;
use notchling_engine::sessions::names::{NameError, NameStore};
use notchling_engine::sessions::Roots;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("daemon").join("session-names.json")
}

pub fn row_ids(tool: &str, session_id: &str) -> Vec<String> {
    let mut ids = vec![session_id.to_string()];
    if matches!(tool, "codex" | "agy" | "notchling") && !session_id.contains(':') {
        ids.insert(0, format!("{tool}:{session_id}"));
    }
    ids
}

pub fn titles(roots: &Roots, rows: &mut [Value]) {
    let Some(data_dir) = roots.lanes_file.parent() else {
        return;
    };
    let names = NameStore::new(file(data_dir)).load();
    if names.names.is_empty() {
        return;
    }
    for row in rows.iter_mut() {
        let tool = row.get("tool").and_then(Value::as_str).unwrap_or_default();
        let Some(id) = row.get("session_id").and_then(Value::as_str) else {
            continue;
        };
        let ids = row_ids(tool, id);
        if let Some(name) = ids.iter().find_map(|id| names.get(id)) {
            row["title"] = json!(name);
        }
    }
}

pub struct SessionNames {
    store: NameStore,
    writing: Mutex<()>,
}

pub fn ops(layout: &Layout) -> Arc<SessionNames> {
    Arc::new(SessionNames::new(&layout.data_dir))
}

impl SessionNames {
    pub fn new(data_dir: &Path) -> SessionNames {
        SessionNames {
            store: NameStore::new(file(data_dir)),
            writing: Mutex::new(()),
        }
    }

    fn rename(&self, args: &Value) -> Result<Value, ApiError> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| ApiError::bad_request("session.rename needs id"))?;
        let name = args
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::bad_request("session.rename needs name"))?;
        let _held = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        match self.store.rename(id, name) {
            Ok(saved) => Ok(json!({"free": true, "session": id, "name": saved})),
            Err(NameError::NoId) => Err(ApiError::bad_request("session.rename needs id")),
            Err(NameError::TooLong) => Err(ApiError::bad_request(
                "The name is too long: 200 characters at most.",
            )),
            Err(NameError::NotSaved) => Err(ApiError::internal("The name could not be saved.")),
        }
    }
}

impl OpGroup for SessionNames {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        (op == ops::SESSION_RENAME).then_some(OpSpec::AGENT_ACTS)
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::SESSION_RENAME => self.rename(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "session_names_tests.rs"]
mod tests;
