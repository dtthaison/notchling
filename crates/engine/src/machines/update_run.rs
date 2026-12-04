use super::agent_plan::digest;
use super::engine_plan::{PlanKind, ShownPlan};
use super::registry::Machine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn target(machine: &Machine) -> Value {
    let mut value = json!([
        machine.name,
        machine.host,
        machine.user,
        machine.organization_id(),
        machine.address_list(),
        machine.admin(),
        machine.ssh_key(),
    ]);
    value.sort_all_objects();
    value
}

pub fn plan_digest(plan: &ShownPlan, machines: &[Machine]) -> String {
    let mut hash = Sha256::new();
    hash.update(digest(plan));
    if let PlanKind::UpdateNotchling(names) = &plan.kind {
        for name in names {
            let machine = machines.iter().find(|machine| machine.name == *name);
            hash.update(machine.map_or(Value::Null, target).to_string());
        }
    }
    format!("{:x}", hash.finalize())
}

pub fn same_target(before: &Machine, now: &Machine) -> bool {
    target(before) == target(now) && before.admin_secret() == now.admin_secret()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Progress {
    Waiting,
    Updating,
    Done,
    Failed { reason: String },
}

impl Progress {
    pub fn finished(&self) -> bool {
        matches!(self, Self::Done | Self::Failed { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub machine: String,
    #[serde(flatten)]
    pub progress: Progress,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub rows: Vec<Row>,
}

impl Run {
    pub fn new(id: String, names: Vec<String>) -> Self {
        Self {
            id,
            rows: names
                .into_iter()
                .map(|machine| Row {
                    machine,
                    progress: Progress::Waiting,
                })
                .collect(),
        }
    }

    pub fn running(&self) -> bool {
        self.rows.iter().any(|row| !row.progress.finished())
    }

    pub fn report(&mut self, machine: &str, progress: Progress) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.machine == machine) {
            if !row.progress.finished() {
                row.progress = progress;
            }
        }
    }

    pub fn fail_remaining(&mut self, reason: &str) {
        for row in self.rows.iter_mut().filter(|row| !row.progress.finished()) {
            row.progress = Progress::Failed {
                reason: reason.to_owned(),
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_address_fields_for_the_same_digest_in_live_app_and_daemon_builds() {
        let machine = Machine::new("one", "one.test", "worker");
        let target = target(&machine);
        let fields: Vec<_> = target[4][0].as_object().unwrap().keys().collect();
        assert_eq!(fields, ["host", "kind"]);
    }

    #[test]
    fn tracks_order_and_keeps_terminal_results_when_a_run_stops() {
        let mut run = Run::new("run".into(), vec!["first".into(), "second".into()]);
        assert!(run.running());
        run.report("first", Progress::Updating);
        assert_eq!(run.rows[0].progress, Progress::Updating);
        assert_eq!(run.rows[1].progress, Progress::Waiting);
        run.report("first", Progress::Done);
        run.report("first", Progress::Updating);
        run.fail_remaining("connection lost");
        assert!(!run.running());
        assert_eq!(run.rows[0].progress, Progress::Done);
        assert_eq!(
            run.rows[1].progress,
            Progress::Failed {
                reason: "connection lost".into()
            }
        );
    }
}
