use notchling_engine::app_update::{swap, SwapHost, SwapPlan};
use notchling_engine::machines::process::ProcessRunner;
use notchling_engine::machines::runner::{Call, Runner};
use notchling_local_api::{Client, ClientKind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const HELPER_NAME: &str = "notchling-updater";
const PKILL: &str = "/usr/bin/pkill";
const APP_PROCESS: &str = "Notchling";
const DAEMON_PROCESS: &str = "notchling";
const RUN_SECS: u64 = 120;
const STOP_PAUSE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_secs(1);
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

pub struct LiveHost {
    runner: ProcessRunner,
    socket: Option<PathBuf>,
}

impl LiveHost {
    pub fn new(socket: Option<PathBuf>) -> LiveHost {
        LiveHost {
            runner: ProcessRunner,
            socket,
        }
    }

    fn pkill(&self, name: &str) -> Result<(), String> {
        let argv = vec![PKILL.to_string(), "-x".to_string(), name.to_string()];
        let done = self.runner.run(&Call::secs(argv, RUN_SECS));
        std::thread::sleep(STOP_PAUSE);
        match done.code {
            0 | 1 => Ok(()),
            _ => Err(done.err),
        }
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
        self.pkill(APP_PROCESS)
    }

    fn stop_daemon(&self) -> Result<(), String> {
        self.pkill(DAEMON_PROCESS)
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
    let outcome = swap::apply(&plan, &LiveHost::new(socket));
    let out = plan_file.with_file_name(OUTCOME);
    let bytes = serde_json::to_vec_pretty(&outcome).map_err(|e| e.to_string())?;
    std::fs::write(out, bytes).map_err(|e| e.to_string())?;
    Ok(outcome)
}
