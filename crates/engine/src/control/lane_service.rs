use super::launcher::Launcher;
use super::plan::{Command, Expect, Outcome, Plan, RunStep, Step};
use super::run::{execute, ControlError};
use serde_json::Value;
use std::path::Path;

pub const STOP_TIMEOUT_SECS: u64 = 60;
const STATUS_FILE: &str = "daemon.status.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Supervisor {
    pub pid: u32,
    pub started: String,
}

pub trait Supervisors: Send + Sync {
    fn end(&self, supervisor: &Supervisor) -> bool;
}

pub struct NoSupervisors;

impl Supervisors for NoSupervisors {
    fn end(&self, _supervisor: &Supervisor) -> bool {
        false
    }
}

pub const END_WAIT_MS: u64 = 20_000;
const END_POLL_MS: u64 = 100;

pub struct RealSupervisors;

impl Supervisors for RealSupervisors {
    fn end(&self, supervisor: &Supervisor) -> bool {
        let pid = supervisor.pid.to_string();
        let started = || {
            let out = std::process::Command::new("/bin/ps")
                .args(["-o", "lstart=", "-p", &pid])
                .output()
                .ok()?;
            let text = squeeze(&String::from_utf8_lossy(&out.stdout));
            (!text.is_empty()).then_some(text)
        };
        let term = || {
            std::process::Command::new("/bin/kill")
                .args(["-TERM", &pid])
                .status()
                .is_ok_and(|s| s.success())
        };
        let pause = |ms: u64| std::thread::sleep(std::time::Duration::from_millis(ms));
        end_and_wait(supervisor, &started, &term, &pause, END_WAIT_MS)
    }
}

pub fn end_and_wait(
    supervisor: &Supervisor,
    started: &dyn Fn() -> Option<String>,
    term: &dyn Fn() -> bool,
    pause: &dyn Fn(u64),
    wait_ms: u64,
) -> bool {
    if supervisor.started.is_empty() {
        return false;
    }
    let mine = squeeze(&supervisor.started);
    let alive = || started().is_some_and(|now| now == mine);
    if !alive() || !term() {
        return false;
    }
    let mut waited = 0;
    while alive() {
        if waited >= wait_ms {
            return false;
        }
        pause(END_POLL_MS);
        waited += END_POLL_MS;
    }
    true
}

fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn read_supervisor(config_dir: &Path) -> Option<Supervisor> {
    let text = std::fs::read_to_string(config_dir.join(STATUS_FILE)).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let pid = u32::try_from(value.get("supervisorPid")?.as_u64()?).ok()?;
    let started = value
        .get("supervisorProcStart")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    (pid > 1).then_some(Supervisor { pid, started })
}

pub fn plan_stop_service(config_dir: &str) -> Plan {
    Plan {
        steps: vec![Step::Run(RunStep {
            command: Command::new(&["claude", "daemon", "stop", "--any"])
                .for_config_dir(Some(config_dir)),
            timeout_secs: STOP_TIMEOUT_SECS,
            expect: Expect::ExitZero,
            required: true,
            keep_going: false,
            pause_after_ms: 0,
        })],
        outcome: Outcome::Done,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restarted {
    Stopped,
    Ended,
}

pub fn restart_service(
    config_dir: &Path,
    launcher: &dyn Launcher,
    supervisors: &dyn Supervisors,
) -> Result<Restarted, ControlError> {
    let plan = plan_stop_service(&config_dir.to_string_lossy());
    match execute(&plan, launcher, &|_| {}) {
        Ok(_) => Ok(Restarted::Stopped),
        Err(error) => match read_supervisor(config_dir) {
            Some(supervisor) if supervisors.end(&supervisor) => Ok(Restarted::Ended),
            _ => Err(error),
        },
    }
}
