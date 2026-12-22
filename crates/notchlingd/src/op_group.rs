use notchling_local_api::{ApiError, Caller, OpSpec, Tier};
use serde_json::Value;
use std::sync::Arc;

pub trait OpGroup: Send + Sync {
    fn spec(&self, op: &str) -> Option<OpSpec>;
    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError>;
    fn topics(&self) -> &[&'static str] {
        &[]
    }
    fn topic_tier(&self, _topic: &str) -> Option<Tier> {
        None
    }
    fn session_ids(&self, _row: &str) -> Vec<String> {
        Vec::new()
    }
    fn session_removed(&self, _row: &str) {}
}

pub fn removing(
    groups: &[Arc<dyn OpGroup>],
    row: Option<&str>,
    run: impl FnOnce() -> Result<Value, ApiError>,
) -> Result<Value, ApiError> {
    let ids: Vec<String> = row.map_or_else(Vec::new, |row| {
        let others = groups.iter().flat_map(|group| group.session_ids(row));
        others.chain([row.to_string()]).collect()
    });
    let done = run();
    if done.is_ok() {
        for id in &ids {
            for group in groups {
                group.session_removed(id);
            }
        }
    }
    done
}
