use notchling_engine::app_update::{sign, swap, updates_dir, SwapHost, SwapPlan};
use notchling_engine::machines::dist_manifest::plain_team;
use notchling_engine::machines::process::ProcessRunner;
use notchling_engine::machines::runner::{Call, Runner};
use notchling_local_api::ops::{UPDATE_REDEEM, UPDATE_STATUS};
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

const HELPER_NAME: &str = "notchling-updater";
const KILL: &str = "/bin/kill";
const PS: &str = "/bin/ps";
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

pub fn ps_argv() -> Vec<String> {
    [PS, "-axo", "pid=,comm="].map(str::to_string).to_vec()
}

pub fn started_argv(pid: u32) -> Vec<String> {
    let pid = pid.to_string();
    [PS, "-o", "lstart=", "-p", pid.as_str()]
        .map(str::to_string)
        .to_vec()
}

pub fn started_of(runner: &dyn Runner, pid: u32) -> Option<String> {
    let done = runner.run(&Call::secs(started_argv(pid), RUN_SECS));
    let text = done.out.trim();
    (done.code == 0 && !text.is_empty()).then(|| text.to_string())
}

pub fn owned(listing: &str, installed: &Path) -> Vec<u32> {
    let inside = installed.join("Contents");
    let rows = listing.lines().filter_map(|line| {
        let (pid, path) = line.trim().split_once(char::is_whitespace)?;
        Some((
            pid.parse::<u32>().ok()?,
            Path::new(path.trim()).to_path_buf(),
        ))
    });
    rows.filter(|(pid, path)| *pid > 1 && path.starts_with(&inside))
        .map(|(pid, _)| pid)
        .collect()
}

pub fn running(listing: &str, pid: u32) -> bool {
    listing.lines().any(|line| {
        line.split_whitespace()
            .next()
            .and_then(|p| p.parse::<u32>().ok())
            == Some(pid)
    })
}

pub struct LiveHost {
    runner: Arc<dyn Runner>,
    socket: Option<PathBuf>,
    installed: PathBuf,
    want: String,
    app_pid: Option<u32>,
    daemon_pid: Option<u32>,
    app_started: Option<String>,
    daemon_started: Option<String>,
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
            installed: plan.installed.clone(),
            want: plan.to.clone(),
            app_pid: plan.app_pid.filter(|p| stops.contains(p)),
            daemon_pid: plan.daemon_pid.filter(|p| stops.contains(p)),
            app_started: plan.app_started.clone(),
            daemon_started: plan.daemon_started.clone(),
        }
    }

    fn output(&self, argv: Vec<String>) -> Result<String, String> {
        let done = self.runner.run(&Call::secs(argv, RUN_SECS));
        match done.code {
            0 => Ok(done.out),
            _ => Err(done.err),
        }
    }

    fn ours(&self) -> Result<Vec<u32>, String> {
        let listing = self.output(ps_argv())?;
        Ok(self.ours_in(&listing))
    }

    fn ours_in(&self, listing: &str) -> Vec<u32> {
        let me = std::process::id();
        let pids = owned(listing, &self.installed);
        pids.into_iter().filter(|p| *p != me).collect()
    }

    fn alive(&self, pid: u32) -> bool {
        let probe = self.runner.run(&Call::secs(kill_argv("-0", pid), RUN_SECS));
        probe.code == 0
    }

    fn stop(&self, pid: Option<u32>, started: Option<&str>) -> Result<(), String> {
        let Some(pid) = pid else {
            return Ok(());
        };
        let listing = self.output(ps_argv())?;
        if !running(&listing, pid) {
            return Ok(());
        }
        if !self.ours_in(&listing).contains(&pid) {
            return Err(format!("process {pid} isn't part of Notchling"));
        }
        let now = started_of(self.runner.as_ref(), pid);
        if started.is_none() || now.as_deref() != started {
            return Err(format!("process {pid} isn't the one the plan named"));
        }
        self.end(pid)
    }

    fn end(&self, pid: u32) -> Result<(), String> {
        let sent = self
            .runner
            .run(&Call::secs(kill_argv("-TERM", pid), RUN_SECS));
        if sent.code != 0 {
            if self.alive(pid) {
                return Err(format!("process {pid} couldn't be stopped"));
            }
            return Ok(());
        }
        let deadline = Instant::now() + STOP_WAIT;
        while Instant::now() < deadline {
            if !self.alive(pid) {
                return Ok(());
            }
            std::thread::sleep(POLL);
        }
        Err(format!("process {pid} did not stop"))
    }

    fn ask(&self, op: &str, args: Value) -> Result<Value, String> {
        let layout = crate::layout::Layout::from_env(self.socket.as_deref());
        let layout = layout.ok_or("Notchling's folder wasn't found")?;
        let version = env!("CARGO_PKG_VERSION");
        let mut client =
            Client::connect(&layout.socket, ClientKind::Cli, version).map_err(|e| e.to_string())?;
        client.call(op, args).map_err(|e| e.to_string())
    }

    fn team(&self, app: &Path) -> Option<String> {
        let done = self
            .runner
            .run(&Call::secs(sign::describe_argv(app), RUN_SECS));
        (done.code == 0).then(|| sign::team_of(&done.err)).flatten()
    }
}

pub fn same_volume(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        a.exists() && b.exists()
    }
}

pub fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".notchling-update-{}", std::process::id()));
    let made = std::fs::File::create(&probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    made
}

impl SwapHost for LiveHost {
    fn run(&self, argv: &[String]) -> Result<(), String> {
        self.output(argv.to_vec()).map(|_| ())
    }

    fn redeem(&self, token: &str) -> Result<Option<String>, String> {
        let reply = self.ask(UPDATE_REDEEM, json!({ "token": token }))?;
        redeemed_team(&reply)
    }

    fn verify(&self, plan: &SwapPlan) -> Result<(), String> {
        let folder = plan.installed.parent().ok_or("no Applications folder")?;
        if !writable(folder) || !same_volume(folder, &plan.staged) {
            return Err(format!("Notchling can't write to {}", folder.display()));
        }
        self.output(sign::verify_argv(&plan.staged))?;
        if plan.release_team.is_none() {
            return Ok(());
        }
        let staged = self.team(&plan.staged);
        plan.team_check(staged.as_deref())
    }

    fn quiet(&self) -> Result<(), String> {
        let status = self.ask(UPDATE_STATUS, json!({}))?;
        match status.get("held").and_then(Value::as_u64) {
            Some(0) => Ok(()),
            _ => Err("messages are still waiting to be sent".into()),
        }
    }

    fn stop_app(&self) -> Result<(), String> {
        self.stop(self.app_pid, self.app_started.as_deref())
    }

    fn stop_daemon(&self) -> Result<(), String> {
        self.stop(self.daemon_pid, self.daemon_started.as_deref())
    }

    fn stop_new(&self, installed: &Path) -> Result<(), String> {
        if installed != self.installed {
            return Err("only the installed Notchling can be stopped".into());
        }
        self.ours()?.into_iter().try_for_each(|pid| self.end(pid))
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<(), String> {
        std::fs::rename(from, to).map_err(|e| e.to_string())
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn daemon_answers(&self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        while Instant::now() < deadline {
            let status = self.ask(UPDATE_STATUS, json!({}));
            if reports(status.ok().as_ref(), &self.want) {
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

pub const RELEASE_TEAM: &str = "releaseTeam";

pub fn redeemed_team(reply: &Value) -> Result<Option<String>, String> {
    let unconfirmed = || "Notchling didn't confirm the release's team".to_string();
    match reply.get(RELEASE_TEAM).ok_or_else(unconfirmed)? {
        Value::Null => Ok(None),
        Value::String(team) if plain_team(team) => Ok(Some(team.clone())),
        _ => Err(unconfirmed()),
    }
}

pub fn reports(status: Option<&Value>, want: &str) -> bool {
    let current = status
        .and_then(|s| s.get("current"))
        .and_then(Value::as_str);
    current == Some(want)
}

pub fn apply(plan_file: &Path, socket: Option<PathBuf>) -> Result<swap::Outcome, String> {
    let plan = checked(plan_file, socket.as_deref());
    let outcome = plan.map(|plan| swap::apply(&plan, &LiveHost::new(socket, &plan)));
    forget_copy();
    let outcome = outcome?;
    let out = plan_file.with_file_name(OUTCOME);
    let bytes = serde_json::to_vec_pretty(&outcome).map_err(|e| e.to_string())?;
    std::fs::write(out, bytes).map_err(|e| e.to_string())?;
    Ok(outcome)
}

fn checked(plan_file: &Path, socket: Option<&Path>) -> Result<SwapPlan, String> {
    let layout = crate::layout::Layout::from_env(socket);
    let layout = layout.ok_or("Notchling's folder wasn't found")?;
    let text = std::fs::read_to_string(plan_file).map_err(|e| e.to_string())?;
    let plan: SwapPlan = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let updates = updates_dir(&layout.data_dir);
    swap::validate(&plan, plan_file, &updates, Path::new(swap::INSTALLED))?;
    Ok(plan)
}

pub fn helper_dir(exe: &Path) -> Option<&Path> {
    let named = exe.file_name()? == HELPER_NAME;
    let dir = exe.parent()?;
    let ours = dir.file_name()?.to_string_lossy().starts_with(HELPER_NAME);
    (named && ours).then_some(dir)
}

fn forget_copy() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if let Some(dir) = helper_dir(&exe) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
#[path = "update_helper_tests.rs"]
mod tests;
