use crate::bots_loop::Sweep;
use crate::delivery_ops::{bad_value, project_arg};
use crate::delivery_train::{Train, EVERY_MS};
use crate::op_group::OpGroup;
use notchling_engine::delivery::train::gates::{self, Gates, Memo, Pass};
use notchling_engine::github::Repo;
use notchling_local_api::{ops, ApiError, Caller, OpSpec};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};

pub const HINT: &str = "No pass has run yet. The gate is posted while the train is on and the project's phase is 1 or more: notchling delivery train run --project owner/repo.";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
pub struct Board {
    passes: Mutex<BTreeMap<String, Pass>>,
}

impl Board {
    fn keep(&self, pass: Pass) {
        lock(&self.passes).insert(pass.project.clone(), pass);
    }

    fn all(&self) -> BTreeMap<String, Pass> {
        lock(&self.passes).clone()
    }
}

pub struct GateSweep {
    train: Arc<Train>,
    gates: Arc<dyn Gates>,
    board: Arc<Board>,
    memos: Mutex<BTreeMap<String, Memo>>,
    passing: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
}

impl GateSweep {
    pub fn new(train: Arc<Train>, gates: Arc<dyn Gates>, board: Arc<Board>) -> GateSweep {
        GateSweep {
            train,
            gates,
            board,
            memos: Mutex::new(BTreeMap::new()),
            passing: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn pass(&self, repo: &Repo) -> Pass {
        let project = repo.full();
        let turn = lock(&self.passing)
            .entry(project.clone())
            .or_default()
            .clone();
        let _turn = lock(&turn);
        let at = self.train.now();
        let (config, text) = match self.train.config_text(repo) {
            Ok(found) => found,
            Err(error) => {
                self.train.unpin_gate(&project);
                return Pass::failed(&project, at, error);
            }
        };
        let mut memo = lock(&self.memos).remove(&project).unwrap_or_default();
        let policy = self.train.gate_policy(repo, &config);
        let pass = gates::sweep(
            self.gates.as_ref(),
            repo,
            &config,
            text.as_deref(),
            &policy,
            &mut memo,
            at,
        );
        lock(&self.memos).insert(project, memo);
        pass
    }
}

impl Sweep for GateSweep {
    fn sweep(&self, _now_ms: i64) {
        if !self.train.switch().is_on() {
            return;
        }
        for repo in self.train.repos() {
            if !self.train.switch().is_on() {
                return;
            }
            let pass = self.pass(&repo);
            self.board.keep(pass);
        }
    }

    fn every_ms(&self) -> i64 {
        EVERY_MS
    }
}

pub struct DeliveryGateOps {
    train: Arc<Train>,
    board: Arc<Board>,
}

fn row(pass: &Pass) -> Value {
    let prs: Vec<Value> = pass
        .rows
        .iter()
        .map(|r| {
            json!({
                "pr": r.pr, "head": r.head, "tier": r.tier,
                "posted": r.posted, "merges": r.merges, "reason": r.reason,
            })
        })
        .collect();
    json!({
        "project": pass.project, "at": pass.at, "main": pass.main,
        "postedNow": pass.posted_now, "error": pass.error, "prs": prs,
    })
}

impl DeliveryGateOps {
    pub fn new(train: Arc<Train>, board: Arc<Board>) -> Arc<DeliveryGateOps> {
        Arc::new(DeliveryGateOps { train, board })
    }

    pub fn status(&self, args: &Value) -> Result<Value, ApiError> {
        let mut all = self.board.all();
        let rows: Vec<Value> = match project_arg(args)? {
            Some(name) => {
                let repo = Repo::parse(&name)
                    .ok()
                    .or_else(|| {
                        self.train
                            .projects()
                            .into_iter()
                            .find(|(project, _)| *project == name)
                            .and_then(|(_, repo)| Repo::parse(&repo).ok())
                    })
                    .ok_or_else(|| bad_value(format!("{name} is not a project Notchling knows")))?;
                all.remove(&repo.full()).iter().map(row).collect()
            }
            None => all.values().map(row).collect(),
        };
        let empty = rows.is_empty();
        let mut reply = json!({"on": self.train.switch().is_on(), "projects": rows});
        if empty {
            if let Some(map) = reply.as_object_mut() {
                map.insert("hint".into(), json!(HINT));
            }
        }
        Ok(reply)
    }
}

impl OpGroup for DeliveryGateOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELIVERY_GATE_STATUS => Some(OpSpec::AGENT_READ),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_GATE_STATUS => self.status(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
