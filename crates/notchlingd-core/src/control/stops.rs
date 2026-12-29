use crate::acting_ops::{now_ms, ActingOps};
use crate::outbox_ops::OutboxOps;
use notchling_engine::contract::claude::job_command::{self, JobCommand};
use notchling_engine::control::{
    execute, job_id_in_launch_output, Command, ControlError, LaunchError, LaunchOutput, Launcher,
    Plan, PtyScript,
};
use notchling_engine::outbox::{Row, Via};
pub use notchling_engine::outbox::{StopBy, StopRecord};
use notchling_engine::sessions::fresh::{self, Ended};
use notchling_engine::sessions::{Agent, AgentTarget};
use notchling_events::envelope::ActorTier;
use notchling_events::scope;
use notchling_local_api::{ApiError, Caller, ClientKind, ErrorCode, Tier};
use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

const STOP_WRITTEN_MS: i64 = 10_000;

thread_local! {
    static STOPPER: RefCell<Option<StopBy>> = const { RefCell::new(None) };
}

struct StopperGuard(Option<StopBy>);

impl Drop for StopperGuard {
    fn drop(&mut self) {
        STOPPER.with(|slot| *slot.borrow_mut() = self.0.take());
    }
}

pub fn with_stopper<R>(by: StopBy, f: impl FnOnce() -> R) -> R {
    let previous = STOPPER.with(|slot| slot.borrow_mut().replace(by));
    let _guard = StopperGuard(previous);
    f()
}

pub fn current_stopper(caller: Option<&Caller>) -> StopBy {
    if let Some(by) = STOPPER.with(|slot| slot.borrow().clone()) {
        return by;
    }
    if let Some(actor) = scope::current().actor {
        return match actor.tier {
            ActorTier::Phone => StopBy::User {
                via: Some("phone".into()),
            },
            ActorTier::Agent => StopBy::Agent { session: None },
            ActorTier::Daemon => StopBy::Notchling { why: None },
            ActorTier::App => StopBy::User {
                via: actor.via.map(|via| via.name().to_string()),
            },
        };
    }
    match caller {
        Some(caller) if caller.tier == Tier::Agent => StopBy::Agent { session: None },
        Some(caller) => match caller.client {
            ClientKind::App => StopBy::User {
                via: Some("app".into()),
            },
            ClientKind::Cli => StopBy::User {
                via: Some("cli".into()),
            },
            ClientKind::Node => StopBy::Notchling {
                why: Some("node".into()),
            },
            ClientKind::Hook => StopBy::Notchling {
                why: Some("hook".into()),
            },
        },
        None => StopBy::User { via: None },
    }
}

pub(crate) fn stopper_of_row(row: &Row) -> StopBy {
    match row.via {
        Via::Agent => StopBy::Agent {
            session: row
                .options
                .as_ref()
                .and_then(|o| o.get("by"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
        },
        Via::Phone => StopBy::User {
            via: Some("phone".into()),
        },
        Via::Notch => StopBy::User {
            via: Some("notch".into()),
        },
        Via::Chat => StopBy::User {
            via: Some("chat".into()),
        },
    }
}

pub(crate) fn via_of_current() -> Via {
    match current_stopper(None) {
        StopBy::Agent { .. } => Via::Agent,
        StopBy::User { via } if via.as_deref() == Some("phone") => Via::Phone,
        StopBy::User { via } if via.as_deref() == Some("notch") => Via::Notch,
        _ => Via::Chat,
    }
}

pub(crate) fn record_stop_with<T>(
    outbox: Option<&OutboxOps>,
    id: &str,
    by: StopBy,
    run: impl FnOnce() -> Result<T, ApiError>,
) -> Result<T, ApiError> {
    let Some(outbox) = outbox else {
        return run();
    };
    let store = outbox.store();
    let previous = store.stop_record(id);
    let keep_previous = match &previous {
        Err(_) => matches!(by, StopBy::Agent { .. }),
        Ok(Some(prev)) => prev.by == by || matches!(by, StopBy::Agent { .. }),
        Ok(None) => false,
    };
    let written = if keep_previous {
        None
    } else {
        match store.record_stop_keeping(id, now_ms(), by, || outbox.listed_ids()) {
            Ok(record) => Some(record),
            Err(why) => {
                eprintln!("notchling: saving stop record for {id} failed ({why})");
                store.note_failed_stop(id);
                None
            }
        }
    };
    let result = run();
    if let Err(err) = &result {
        let definite_no_stop = matches!(
            err.code,
            ErrorCode::BadRequest | ErrorCode::Forbidden | ErrorCode::Unimplemented
        );
        if definite_no_stop {
            if let (Some(own_seq), Ok(prev)) = (written.as_ref().and_then(|r| r.seq), &previous) {
                let _ = store.undo_stop(id, own_seq, prev.as_ref());
            }
        }
    }
    result
}

pub(crate) fn stop_before_in(outbox: Option<&OutboxOps>, id: &str) -> Option<Option<u64>> {
    outbox?
        .store()
        .stop_record(id)
        .ok()
        .flatten()
        .map(|r| r.seq)
}

pub(crate) fn clear_stop_after_in(
    outbox: Option<&OutboxOps>,
    id: &str,
    before: Option<Option<u64>>,
) {
    let Some(outbox) = outbox else {
        return;
    };
    let by = current_stopper(None);
    let agent = match &by {
        StopBy::User { .. } => None,
        StopBy::Agent {
            session: Some(session),
        } => Some(session.as_str()),
        _ => return,
    };
    let _ = outbox.store().clear_stop_if(id, before, agent);
}

type Ran = Result<LaunchOutput, LaunchError>;

fn worked(ran: &Ran) -> bool {
    ran.as_ref().is_ok_and(|out| out.code == 0)
}

struct Noting<'a> {
    acting: &'a ActingOps,
    inner: &'a dyn Launcher,
}

impl Launcher for Noting<'_> {
    fn run(&self, command: &Command, timeout: Duration) -> Ran {
        self.acting
            .noting(command, |command| self.inner.run(command, timeout))
    }

    fn run_pty(&self, script: &PtyScript) -> Result<bool, LaunchError> {
        self.inner.run_pty(script)
    }
}

pub struct NotingLauncher {
    acting: Arc<ActingOps>,
    inner: Arc<dyn Launcher>,
}

impl NotingLauncher {
    pub fn new(acting: Arc<ActingOps>, inner: Arc<dyn Launcher>) -> NotingLauncher {
        NotingLauncher { acting, inner }
    }
}

impl Launcher for NotingLauncher {
    fn run(&self, command: &Command, timeout: Duration) -> Ran {
        let run = |command: &Command| self.inner.run(command, timeout);
        let JobCommand::Stop(job) = job_command::read(command) else {
            return self.acting.noting(command, run);
        };
        self.acting.about_to_stop(job);
        let ran = self.acting.noting(command, run);
        if !worked(&ran) && !matches!(ran, Err(LaunchError::Timeout(_))) {
            self.acting.not_stopped(job);
        }
        ran
    }

    fn run_pty(&self, script: &PtyScript) -> Result<bool, LaunchError> {
        self.inner.run_pty(script)
    }
}

impl ActingOps {
    pub(crate) fn run_raw(&self, plan: &Plan) -> Result<Option<String>, ControlError> {
        let noting = Noting {
            acting: self,
            inner: self.launcher.as_ref(),
        };
        self.run_through(plan, &noting)
    }

    pub(crate) fn run_unnoted(&self, plan: &Plan) -> Result<Option<String>, ControlError> {
        self.run_through(plan, self.launcher.as_ref())
    }

    fn run_through(
        &self,
        plan: &Plan,
        launcher: &dyn Launcher,
    ) -> Result<Option<String>, ControlError> {
        let pause = |ms: u64| (self.pause)(ms);
        execute(plan, launcher, &pause).map(|report| report.job_id)
    }

    fn noting(&self, command: &Command, run: impl FnOnce(&Command) -> Ran) -> Ran {
        match job_command::read(command) {
            JobCommand::Stop(job) => {
                let job = self.respawns.goes_by(job, now_ms());
                let aimed = self.aimed(command, &job);
                self.stopping(&job, || run(&aimed))
            }
            JobCommand::Respawn(job) => {
                let before = self.saved_stop(job);
                let ran = run(command);
                if worked(&ran) {
                    self.forget_stop(job, before);
                }
                ran
            }
            JobCommand::Start { resumes, lane } => {
                let began = now_ms();
                let ran = run(command);
                let said = ran.as_ref().map(LaunchOutput::combined).unwrap_or_default();
                if let Some(job) = job_id_in_launch_output(&said) {
                    if worked(&ran) && resumes {
                        let stop = fresh::job_stop(&self.roots, &job);
                        self.respawns
                            .moved(&job, now_ms(), stop, lane.map(String::from));
                    }
                    self.forget_stop(&job, Some(began));
                }
                ran
            }
            JobCommand::Other => run(command),
        }
    }

    fn aimed(&self, command: &Command, job: &str) -> Command {
        let mut aimed = command.clone();
        if let Some(named) = aimed.argv.last_mut() {
            *named = job.to_string();
        }
        match self.respawns.moved_to(job, now_ms()) {
            Some(lane) => aimed.for_config_dir(lane.as_deref()),
            None => aimed,
        }
    }

    fn stopping(&self, job: &str, run: impl FnOnce() -> Ran) -> Ran {
        let _runs = self.respawns.stop_runs(job);
        let before = self.saved_stop(job);
        let mine = self.save_stop(job);
        let ran = run();
        if worked(&ran) {
            self.save_stop(job);
            self.respawns.came_up(job);
        } else if matches!(ran, Err(LaunchError::Timeout(_))) {
            self.save_stop(job);
        } else {
            self.forget_stop(job, Some(mine));
            self.put_back(job, before);
        }
        ran
    }

    fn put_back(&self, job: &str, before: Option<i64>) {
        if let (Some(outbox), Some(at), None) = (self.outbox(), before, self.saved_stop(job)) {
            let _ = outbox.store().note_stop(job, at);
        }
    }

    pub(crate) fn about_to_stop(&self, job: &str) {
        self.save_stop(job);
        self.respawn_guarded(job, || ());
    }

    pub(crate) fn not_stopped(&self, job: &str) {
        if self.job_runs(job) {
            self.forget_stop(job, self.saved_stop(job));
        }
    }

    fn save_stop(&self, job: &str) -> i64 {
        let at = now_ms();
        if let Some(outbox) = self.outbox() {
            let _ = outbox.store().note_stop(job, at);
        }
        at
    }

    pub(crate) fn saved_stop(&self, job: &str) -> Option<i64> {
        self.outbox()?.store().stop_noted(job).ok()?
    }

    pub(crate) fn forget_stop(&self, job: &str, until: Option<i64>) {
        if let (Some(outbox), Some(until)) = (self.outbox(), until) {
            let _ = outbox.store().forget_stop(job, until);
        }
    }

    pub(crate) fn has_ended(&self, agent: &Agent) -> bool {
        let AgentTarget::Job(job) = &agent.target else {
            return false;
        };
        let look = fresh::Look {
            process: &crate::process_facts::process,
            settled: &|_| false,
        };
        match fresh::job_ended(&self.roots, &look, job) {
            Ended::Stopped | Ended::Done | Ended::Vanished => true,
            Ended::No | Ended::Unknown => false,
        }
    }

    pub fn is_session_running(&self, id: &str) -> bool {
        self.codex.get().is_some_and(|c| c.is_row_running(id))
            || self.agy.get().is_some_and(|a| a.runs(id))
            || self.agents.get().is_some_and(|h| h.is_row_running(id))
    }

    pub(crate) fn stop_noted(&self, job: &str) -> Option<i64> {
        let at = self.saved_stop(job)?;
        if self.respawns.stopping(job) {
            return Some(at);
        }
        let written = fresh::job_written(&self.roots, job);
        written
            .is_none_or(|written| written <= at + STOP_WRITTEN_MS)
            .then_some(at)
    }
}

#[cfg(test)]
#[path = "stops_tests.rs"]
mod stops_tests;
