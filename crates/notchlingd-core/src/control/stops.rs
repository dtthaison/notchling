use crate::acting_ops::{now_ms, ActingOps};
use notchling_engine::control::{
    execute, job_id_in_launch_output, Command, ControlError, LaunchError, LaunchOutput, Launcher,
    Plan, PtyScript, CONFIG_DIR_VAR,
};
use notchling_engine::sessions::fresh::{self, Ended};
use notchling_engine::sessions::{Agent, AgentTarget};
use std::sync::Arc;
use std::time::Duration;

const STOP_WRITTEN_MS: i64 = 10_000;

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
        let Some(job) = stopped_by(command) else {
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

fn stopped_by(command: &Command) -> Option<&str> {
    match command.argv.as_slice() {
        [claude, verb, job] if claude == "claude" && verb == "stop" => Some(job),
        _ => None,
    }
}

fn respawned_by(command: &Command) -> Option<&str> {
    match command.argv.as_slice() {
        [claude, verb, job] if claude == "claude" && verb == "respawn" => Some(job),
        _ => None,
    }
}

fn starts(command: &Command) -> bool {
    let words = &command.argv;
    words.first().is_some_and(|word| word == "claude") && words.iter().any(|word| word == "--bg")
}

fn resumes(command: &Command) -> bool {
    command.argv.iter().any(|word| word == "--resume")
}

fn lane_of(command: &Command) -> Option<String> {
    command.env.get(CONFIG_DIR_VAR).cloned().flatten()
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
        if let Some(job) = stopped_by(command) {
            let job = self.respawns.goes_by(job, now_ms());
            let aimed = self.aimed(command, &job);
            return self.stopping(&job, || run(&aimed));
        }
        if let Some(job) = respawned_by(command) {
            let before = self.saved_stop(job);
            let ran = run(command);
            if worked(&ran) {
                self.forget_stop(job, before);
            }
            return ran;
        }
        if starts(command) {
            let began = now_ms();
            let ran = run(command);
            let said = ran.as_ref().map(LaunchOutput::combined).unwrap_or_default();
            if let Some(job) = job_id_in_launch_output(&said) {
                if worked(&ran) && resumes(command) {
                    let stop = fresh::job_stop(&self.roots, &job);
                    self.respawns.moved(&job, now_ms(), stop, lane_of(command));
                }
                self.forget_stop(&job, Some(began));
            }
            return ran;
        }
        run(command)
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
