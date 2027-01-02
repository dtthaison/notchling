use super::cargo_queue::{heavy_cargo, heavy_step, Permit, Place, ALIVE_EVERY, DEFAULT_JOBS};
use crate::checks_gate_run::Waited;
use crate::checks_ops::ChecksOps;
use crate::checks_project::project_of;
use notchling_local_api::{ApiError, ErrorCode};
use notchling_locale as t;
use notchling_work::checks::config::ResolvedSet;
use serde_json::{json, Value};
use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

pub type Limit = Arc<dyn Fn() -> usize + Send + Sync>;
pub type Alive = Arc<dyn Fn(&str) -> bool + Send + Sync>;

const MAX_SCRIPT_READ: u64 = 262_144;

fn script_heavy(root: &Path, relative: &str) -> bool {
    let path = root.join(relative);
    let Ok(meta) = std::fs::metadata(&path) else {
        return false;
    };
    meta.is_file()
        && meta.len() <= MAX_SCRIPT_READ
        && std::fs::read_to_string(&path).is_ok_and(|text| heavy_cargo(&text))
}

fn folder_name(root: &Path, fallback: &str) -> String {
    root.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(fallback)
        .to_string()
}

impl ChecksOps {
    pub fn link_cargo_limit(&self, limit: Limit) {
        let _ = self.gate.limit.set(limit);
    }

    pub fn link_alive(&self, alive: Alive) {
        let _ = self.gate.alive.set(alive);
    }

    fn cargo_limit(&self) -> usize {
        self.gate.limit.get().map_or(DEFAULT_JOBS, |limit| limit())
    }

    pub(crate) fn heavy_set(&self, set: &ResolvedSet, root: &Path) -> bool {
        set.steps.iter().any(|step| heavy_step(&step.run))
            || set.scripts.keys().any(|path| script_heavy(root, path))
    }

    pub(crate) fn cargo_permit(
        &self,
        root: &Path,
        cancel: &dyn Fn() -> bool,
        session: Option<&str>,
    ) -> Result<Permit<'_>, ApiError> {
        let alive = self.gate.alive.get().cloned();
        let checked: Cell<Option<(Instant, bool)>> = Cell::new(None);
        let wanted = || {
            if cancel() || !root.is_dir() {
                return false;
            }
            let (Some(session), Some(alive)) = (session, &alive) else {
                return true;
            };
            match checked.get() {
                Some((at, kept)) if at.elapsed() < ALIVE_EVERY => kept,
                _ => {
                    let kept = alive(session);
                    checked.set(Some((Instant::now(), kept)));
                    kept
                }
            }
        };
        let folder = root.display().to_string();
        let name = folder_name(root, &folder);
        self.gate
            .lane
            .acquire(&folder, &name, &|| self.cargo_limit(), &wanted)
            .ok_or_else(|| {
                ApiError::new(ErrorCode::Unavailable, "The run left the line.")
                    .with_data(json!({"reason": "busy", "cancelled": true}))
            })
    }

    pub(crate) fn queued_on(&self, folder: &str) -> Option<String> {
        match self.gate.lane.place_of(folder)? {
            Place::Waiting { on, .. } => Some(on),
            Place::Running { .. } => None,
        }
    }

    pub(crate) fn still_waiting(&self, folder: &str) -> Waited {
        match self.queued_on(folder) {
            Some(_) => Waited::Queued,
            None => Waited::Running,
        }
    }

    pub(crate) fn pass_fields_for(
        &self,
        why: notchling_work::checks::gate::PassReason,
        event: &Value,
    ) -> Value {
        use notchling_work::checks::gate::PassReason;
        let on = (why == PassReason::Queued)
            .then(|| project_of(Path::new(event["cwd"].as_str()?)))
            .flatten()
            .and_then(|root| self.queued_on(&root.display().to_string()));
        match on {
            Some(on) => json!({
                "why": why.as_str(),
                "waitingFor": on,
                "note": t::inbox::checks_gate_queued(&on),
            }),
            None => super::pass_fields(why),
        }
    }

    pub(crate) fn queue_op(&self, _args: &Value) -> Result<Value, ApiError> {
        let mut reply = self.gate.lane.snapshot();
        reply["limit"] = json!(self.cargo_limit());
        Ok(reply)
    }
}

#[cfg(test)]
#[path = "cargo_lane_tests.rs"]
mod checks_cargo_lane_tests;
