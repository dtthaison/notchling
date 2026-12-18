use notchling_engine::app_update::{swap, SwapHost, SwapPlan};
use notchling_engine::machines::process::ProcessRunner;
use notchling_engine::machines::runner::{Call, Runner};
use notchling_local_api::{Client, ClientKind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HELPER_NAME: &str = "notchling-updater";
const KILL: &str = "/bin/kill";
const RUN_SECS: u64 = 120;
const STOP_WAIT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(200);
pub const OUTCOME: &str = "outcome.json";

pub fn launch(plan: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = std::env::temp_dir().join(format!("{HELPER_NAME}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let copy = dir.join(HELPER_NAME);
    std::fs::copy(&exe, &copy).map_err(|e| e.to_string())?;
    let mut command = Command::new(&copy);
    command
        .args(["update", "apply", "--plan"])
        .arg(plan)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detach(&mut command)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(unix)]
fn detach(command: &mut Command) -> &mut Command {
    use std::os::unix::process::CommandExt;
    command.process_group(0)
}

#[cfg(not(unix))]
fn detach(command: &mut Command) -> &mut Command {
    command
}

pub fn stop_list(plan: &SwapPlan) -> Vec<u32> {
    [plan.app_pid, plan.daemon_pid]
        .into_iter()
        .flatten()
        .filter(|pid| *pid > 1)
        .collect()
}

pub fn kill_argv(signal: &str, pid: u32) -> Vec<String> {
    vec![KILL.to_string(), signal.to_string(), pid.to_string()]
}

pub struct LiveHost {
    runner: Arc<dyn Runner>,
    socket: Option<PathBuf>,
    app_pid: Option<u32>,
    daemon_pid: Option<u32>,
}

impl LiveHost {
    pub fn new(socket: Option<PathBuf>, plan: &SwapPlan) -> LiveHost {
        LiveHost::with_runner(Arc::new(ProcessRunner), socket, plan)
    }

    pub fn with_runner(
        runner: Arc<dyn Runner>,
        socket: Option<PathBuf>,
        plan: &SwapPlan,
    ) -> LiveHost {
        let stops = stop_list(plan);
        LiveHost {
            runner,
            socket,
            app_pid: plan.app_pid.filter(|p| stops.contains(p)),
            daemon_pid: plan.daemon_pid.filter(|p| stops.contains(p)),
        }
    }

    fn stop(&self, pid: Option<u32>) -> Result<(), String> {
        let Some(pid) = pid else {
            return Ok(());
        };
        let sent = self
            .runner
            .run(&Call::secs(kill_argv("-TERM", pid), RUN_SECS));
        if sent.code != 0 {
            return Ok(());
        }
        let deadline = Instant::now() + STOP_WAIT;
        while Instant::now() < deadline {
            let alive = self.runner.run(&Call::secs(kill_argv("-0", pid), RUN_SECS));
            if alive.code != 0 {
                return Ok(());
            }
            std::thread::sleep(POLL);
        }
        Err(format!("process {pid} did not stop"))
    }
}

impl SwapHost for LiveHost {
    fn run(&self, argv: &[String]) -> Result<(), String> {
        let done = self.runner.run(&Call::secs(argv.to_vec(), RUN_SECS));
        match done.code {
            0 => Ok(()),
            _ => Err(done.err),
        }
    }

    fn stop_app(&self) -> Result<(), String> {
        self.stop(self.app_pid)
    }

    fn stop_daemon(&self) -> Result<(), String> {
        self.stop(self.daemon_pid)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        std::fs::rename(from, to).map_err(|e| e.to_string())
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn daemon_answers(&self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        let version = env!("CARGO_PKG_VERSION");
        while Instant::now() < deadline {
            let layout = crate::layout::Layout::from_env(self.socket.as_deref());
            let answered = layout
                .map(|l| Client::connect(&l.socket, ClientKind::Cli, version).is_ok())
                .unwrap_or(false);
            if answered {
                return true;
            }
            std::thread::sleep(POLL);
        }
        false
    }

    fn remove(&self, path: &Path) -> Result<(), String> {
        std::fs::remove_dir_all(path).map_err(|e| e.to_string())
    }
}

pub fn apply(plan_file: &Path, socket: Option<PathBuf>) -> Result<swap::Outcome, String> {
    let text = std::fs::read_to_string(plan_file).map_err(|e| e.to_string())?;
    let plan: SwapPlan = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let outcome = swap::apply(&plan, &LiveHost::new(socket, &plan));
    let out = plan_file.with_file_name(OUTCOME);
    let bytes = serde_json::to_vec_pretty(&outcome).map_err(|e| e.to_string())?;
    std::fs::write(out, bytes).map_err(|e| e.to_string())?;
    Ok(outcome)
}

#[cfg(test)]
#[path = "update_helper_tests.rs"]
mod tests;
