use crate::op_group::OpGroup;
use notchling_engine::bridge::net::files::iso8601;
use notchling_engine::checks::files::DiskFiles;
use notchling_engine::checks::model::Scorecard;
use notchling_engine::checks::{scan, NoSpawn};
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const MAX_KEPT: usize = 64;

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct ChecksOps {
    kept: Mutex<BTreeMap<String, Scorecard>>,
    clock: Clock,
}

impl ChecksOps {
    pub fn new(clock: Clock) -> Arc<ChecksOps> {
        Arc::new(ChecksOps {
            kept: Mutex::new(BTreeMap::new()),
            clock,
        })
    }

    pub fn for_daemon() -> Arc<ChecksOps> {
        ChecksOps::new(Arc::new(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0)
        }))
    }

    fn scan_path(&self, root: &Path) -> Scorecard {
        let label = root.display().to_string();
        let mut card = scan(&label, &DiskFiles::new(root), &NoSpawn);
        card.scanned_at = Some(iso8601((self.clock)()));
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if !kept.contains_key(&label) && kept.len() >= MAX_KEPT {
            if let Some(oldest) = kept
                .iter()
                .min_by(|a, b| a.1.scanned_at.cmp(&b.1.scanned_at))
                .map(|(k, _)| k.clone())
            {
                kept.remove(&oldest);
            }
        }
        kept.insert(label, card.clone());
        card
    }

    fn scan_op(&self, args: &Value) -> Result<Value, ApiError> {
        let root = project_path(args)?.ok_or_else(|| {
            ApiError::bad_request("checks.scan takes {\"path\": an absolute project folder}")
        })?;
        Ok(json!({"scorecard": self.scan_path(&root)}))
    }

    fn scorecard_op(&self, args: &Value) -> Result<Value, ApiError> {
        let Some(root) = project_path(args)? else {
            let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            let cards: Vec<&Scorecard> = kept.values().collect();
            return Ok(json!({"scorecards": cards}));
        };
        let label = root.display().to_string();
        let found = self
            .kept
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&label)
            .cloned();
        let card = match found {
            Some(card) => card,
            None => self.scan_path(&root),
        };
        Ok(json!({"scorecards": [card]}))
    }
}

pub fn project_path(args: &Value) -> Result<Option<PathBuf>, ApiError> {
    let Some(raw) = args.get("path") else {
        return Ok(None);
    };
    let Some(text) = raw.as_str().filter(|t| !t.is_empty()) else {
        return Err(ApiError::bad_request("path must be a folder path"));
    };
    let path = Path::new(text);
    if !path.is_absolute() {
        return Err(ApiError::bad_request("path must be absolute"));
    }
    let real = std::fs::canonicalize(path)
        .map_err(|_| ApiError::bad_request(format!("no folder at {text}")))?;
    if !real.is_dir() {
        return Err(ApiError::bad_request(format!("{text} is not a folder")));
    }
    Ok(Some(real))
}

impl OpGroup for ChecksOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::CHECKS_SCAN | ops::CHECKS_SCORECARD => Some(OpSpec::AGENT_READ),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::CHECKS_SCAN => self.scan_op(args),
            ops::CHECKS_SCORECARD => self.scorecard_op(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "checks_ops_tests.rs"]
mod checks_ops_tests;
