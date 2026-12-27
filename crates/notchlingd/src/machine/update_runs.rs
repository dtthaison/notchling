use super::machines_ops::{forbidden, Machines};
use crate::acting_ops::now_ms;
use crate::inbox_ops::InboxOps;
use notchling_engine::accounts::Secret;
use notchling_engine::inbox::{Action, ActionId, Item, Kind, State};
use notchling_engine::machines::engine_plan::{AdminAnswer, PlanKind};
use notchling_engine::machines::registry::Machine;
use notchling_engine::machines::update_run::{plan_digest, same_target, Progress, Run};
use notchling_local_api::ApiError;
use notchling_locale as t;
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

const HISTORY: usize = 64;
const STEP_LIMIT: Duration = Duration::from_secs(30 * 60);

pub(super) struct Update {
    pub id: String,
    pub machines: Vec<Machine>,
    pub expected: String,
    pub session: Option<String>,
    pub passwords: BTreeMap<String, Secret>,
    pub preparation_error: Option<String>,
}

struct Entry {
    run: Run,
    session: Option<String>,
    complete: bool,
}

pub(super) struct Runs {
    machines: Arc<Machines>,
    inbox: Arc<InboxOps>,
    history: Mutex<VecDeque<Entry>>,
    finished: Condvar,
}

impl Runs {
    pub(super) fn new(machines: Arc<Machines>, inbox: Arc<InboxOps>) -> Self {
        Self {
            machines,
            inbox,
            history: Mutex::default(),
            finished: Condvar::new(),
        }
    }

    fn history(&self) -> MutexGuard<'_, VecDeque<Entry>> {
        self.history
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn get(&self, id: Option<&str>, session: Option<&str>) -> Option<Run> {
        self.history()
            .iter()
            .find(|entry| {
                id.is_none_or(|id| entry.run.id == id)
                    && session.is_none_or(|session| entry.session.as_deref() == Some(session))
            })
            .map(|entry| entry.run.clone())
    }

    pub(super) fn wait(&self, id: &str, session: Option<&str>, wait: Duration) {
        let result = self
            .finished
            .wait_timeout_while(self.history(), wait, |history| {
                history.iter().any(|entry| {
                    entry.run.id == id && entry.session.as_deref() == session && !entry.complete
                })
            });
        drop(result);
    }

    pub(super) fn start(self: &Arc<Self>, update: Update) -> Result<Run, ApiError> {
        self.start_with_limit(update, STEP_LIMIT)
    }

    pub(super) fn start_with_limit(
        self: &Arc<Self>,
        update: Update,
        limit: Duration,
    ) -> Result<Run, ApiError> {
        let names = update
            .machines
            .iter()
            .map(|machine| machine.name.clone())
            .collect();
        let run = Run::new(update.id.clone(), names);
        {
            let mut history = self.history();
            if let Some(same) = history.iter().find(|entry| entry.run.id == update.id) {
                return Ok(same.run.clone());
            }
            if history.front().is_some_and(|entry| !entry.complete) {
                return Err(forbidden(t::cluster::update_already_running(), "busy"));
            }
            history.truncate(HISTORY - 1);
            history.push_front(Entry {
                run: run.clone(),
                session: update.session.clone(),
                complete: false,
            });
        }
        (self.machines.changed)();
        let runs = self.clone();
        if std::thread::Builder::new()
            .name("notchling-machine-update".into())
            .spawn(move || {
                let reason = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    runs.work(&update, limit)
                }))
                .unwrap_or_else(|_| Err(t::cluster::update_interrupted().to_owned()));
                runs.finish(&update.id, reason.err().as_deref());
            })
            .is_err()
        {
            self.finish(&run.id, Some(t::cluster::update_interrupted()));
        }
        Ok(run)
    }

    fn work(&self, update: &Update, limit: Duration) -> Result<(), String> {
        if let Some(reason) = &update.preparation_error {
            return Err(reason.clone());
        }
        let engine = &self.machines.engine;
        let require_switch = update.session.is_some();
        let expected_machines = update.machines.clone();
        let machines = self.machines.clone();
        let check = move |name: &str| {
            if require_switch {
                machines.gate().map_err(|error| error.message)?;
            }
            let expected = expected_machines
                .iter()
                .find(|machine| machine.name == name);
            let current = machines.all();
            let mut matches = current
                .iter()
                .filter(|machine| machine.name.eq_ignore_ascii_case(name));
            if expected
                .is_none_or(|before| !matches.next().is_some_and(|now| same_target(before, now)))
                || matches.next().is_some()
            {
                return Err(t::cluster::update_changed().to_owned());
            }
            Ok(())
        };
        let names = update.machines.iter().map(|m| m.name.clone()).collect();
        let plan = engine.plan("", PlanKind::UpdateNotchling(names))?;
        if plan_digest(&plan, &update.machines) != update.expected {
            engine.cancel(plan.id);
            return Err(t::cluster::update_changed().to_owned());
        }
        let confirmed = engine.confirm(plan.id, AdminAnswer::None)?;
        engine.run_notchling_update(
            confirmed,
            limit,
            check,
            &|name| {
                update
                    .passwords
                    .get(name)
                    .cloned()
                    .map_or(AdminAnswer::None, AdminAnswer::Password)
            },
            &|machine, progress| {
                if let Some(entry) = self
                    .history()
                    .iter_mut()
                    .find(|entry| entry.run.id == update.id)
                {
                    let progress = match progress {
                        Progress::Failed { reason } => Progress::Failed {
                            reason: short_reason(&reason),
                        },
                        other => other,
                    };
                    entry.run.report(machine, progress);
                }
                (self.machines.changed)();
            },
        );
        Ok(())
    }

    fn finish(&self, id: &str, reason: Option<&str>) {
        let run = {
            let mut history = self.history();
            let Some(entry) = history.iter_mut().find(|entry| entry.run.id == id) else {
                return;
            };
            let reason =
                reason.map_or_else(|| t::cluster::update_interrupted().to_owned(), short_reason);
            entry.run.fail_remaining(&reason);
            entry.run.clone()
        };
        self.inbox.raise(notice(&run, now_ms()), None);
        if let Some(entry) = self.history().iter_mut().find(|entry| entry.run.id == id) {
            entry.complete = true;
        }
        self.finished.notify_all();
        (self.machines.changed)();
    }
}

fn short_reason(reason: &str) -> String {
    let reason = reason.trim();
    if reason.is_empty() {
        t::cluster::update_interrupted().to_owned()
    } else {
        reason.chars().take(300).collect()
    }
}

pub(super) fn view(run: Run) -> Value {
    let state = if run.running() {
        "running"
    } else if run
        .rows
        .iter()
        .any(|row| matches!(row.progress, Progress::Failed { .. }))
    {
        "failed"
    } else {
        "done"
    };
    json!({"id": run.id, "state": state, "run": run})
}

fn notice(run: &Run, created_ms: i64) -> Item {
    let failed = run
        .rows
        .iter()
        .any(|row| matches!(row.progress, Progress::Failed { .. }));
    let detail = run
        .rows
        .iter()
        .filter_map(|row| match &row.progress {
            Progress::Done => Some(t::cluster::update_notice_done(&row.machine)),
            Progress::Failed { reason } => {
                Some(t::cluster::update_notice_failed(&row.machine, reason))
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    Item {
        id: format!("machine-update:{}", run.id),
        kind: Kind::Notice,
        title: t::cluster::update_notice_title().to_owned(),
        detail,
        created_ms,
        state: State::Open,
        actions: vec![Action {
            id: ActionId::Done,
            label: t::inbox::decided_done().to_owned(),
            primary: false,
        }],
        needs_you: failed.then_some(true),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_notice_names_successes_and_gives_each_failure_reason() {
        let mut run = Run::new("run-1".into(), vec!["m1".into(), "m2".into(), "m3".into()]);
        run.report("m1", Progress::Done);
        run.report(
            "m2",
            Progress::Failed {
                reason: "Service did not restart".into(),
            },
        );
        run.report("m3", Progress::Done);
        let item = notice(&run, 10);
        assert_eq!(item.id, "machine-update:run-1");
        assert_eq!(
            item.detail,
            "Updated m1.\nCouldn't update m2: Service did not restart\nUpdated m3."
        );
        assert!(item.needs_user());

        let mut clean = Run::new("run-2".into(), vec!["m1".into()]);
        clean.report("m1", Progress::Done);
        assert!(!notice(&clean, 10).needs_user());
    }
}
