use super::sign;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

const SERVICES: &str = "/System/Library/Frameworks/CoreServices.framework/Frameworks";
pub const OPEN: &str = "/usr/bin/open";

pub fn lsregister_bin() -> String {
    format!("{SERVICES}/LaunchServices.framework/Support/lsregister")
}
pub const DAEMON_DEADLINE: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwapPlan {
    pub from: String,
    pub to: String,
    pub installed: PathBuf,
    pub staged: PathBuf,
    pub aside: PathBuf,
    pub identity: Option<String>,
    pub deadline_secs: u64,
    #[serde(default)]
    pub app_pid: Option<u32>,
    #[serde(default)]
    pub daemon_pid: Option<u32>,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub app_started: Option<String>,
    #[serde(default)]
    pub daemon_started: Option<String>,
    #[serde(default)]
    pub release_team: Option<String>,
}

pub const INSTALLED: &str = "/Applications/Notchling.app";
pub const BUNDLE: &str = "Notchling.app";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Run(Vec<String>),
    Quiet,
    StopApp,
    StopDaemon,
    StopNew(PathBuf),
    Rename { from: PathBuf, to: PathBuf },
    WaitDaemon(Duration),
    Remove(PathBuf),
}

pub trait SwapHost {
    fn run(&self, argv: &[String]) -> Result<(), String>;
    fn redeem(&self, token: &str) -> Result<Option<String>, String>;
    fn verify(&self, plan: &SwapPlan) -> Result<(), String>;
    fn quiet(&self) -> Result<(), String>;
    fn stop_app(&self) -> Result<(), String>;
    fn stop_daemon(&self) -> Result<(), String>;
    fn stop_new(&self, installed: &Path) -> Result<(), String>;
    fn rename(&self, from: &Path, to: &Path) -> Result<(), String>;
    fn exists(&self, path: &Path) -> bool;
    fn daemon_answers(&self, within: Duration) -> bool;
    fn remove(&self, path: &Path) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "result", rename_all = "camelCase")]
pub enum Outcome {
    Installed { version: String },
    Refused { why: String },
    RolledBack { why: String },
    Broken { why: String, undo: String },
}

pub fn aside_path(installed: &Path, from: &str) -> PathBuf {
    let name = installed
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Notchling.app".to_string());
    installed.with_file_name(format!(".{name}.{from}.old"))
}

pub fn plan(
    from: &str,
    to: &str,
    installed: &Path,
    staged: &Path,
    identity: Option<String>,
) -> SwapPlan {
    SwapPlan {
        from: from.to_string(),
        to: to.to_string(),
        installed: installed.to_path_buf(),
        staged: staged.to_path_buf(),
        aside: aside_path(installed, from),
        identity,
        deadline_secs: DAEMON_DEADLINE.as_secs(),
        app_pid: None,
        daemon_pid: None,
        token: String::new(),
        app_started: None,
        daemon_started: None,
        release_team: None,
    }
}

fn plain_version(v: &str) -> bool {
    let first = v.starts_with(|c: char| c.is_ascii_digit());
    first
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

pub fn validate(
    plan: &SwapPlan,
    plan_file: &Path,
    updates: &Path,
    canonical: &Path,
) -> Result<(), String> {
    if plan.token.is_empty() {
        return Err("the update plan has no approval".into());
    }
    if !plain_version(&plan.from) || !plain_version(&plan.to) {
        return Err("the update plan names an odd version".into());
    }
    let inside = plan_file.parent() == Some(updates.join(&plan.to).as_path());
    if !inside || plan_file.file_name() != Some(std::ffi::OsStr::new("plan.json")) {
        return Err("the update plan isn't in Notchling's updates folder".into());
    }
    if plan.installed != canonical {
        return Err(format!("only {} can be updated", canonical.display()));
    }
    if plan.staged != updates.join(&plan.to).join(BUNDLE) {
        return Err("the update plan names an odd download".into());
    }
    if plan.aside != aside_path(canonical, &plan.from) {
        return Err("the update plan names an odd old copy".into());
    }
    Ok(())
}

fn lsregister(flag: &str, path: &Path) -> Step {
    Step::Run(vec![
        lsregister_bin(),
        flag.to_string(),
        path.to_string_lossy().into_owned(),
    ])
}

fn launch(path: &Path) -> Step {
    Step::Run(vec![OPEN.to_string(), path.to_string_lossy().into_owned()])
}

impl SwapPlan {
    pub fn stopping(mut self, app: Option<u32>, daemon: Option<u32>) -> SwapPlan {
        self.app_pid = app;
        self.daemon_pid = daemon;
        self
    }

    pub fn started(mut self, app: Option<String>, daemon: Option<String>) -> SwapPlan {
        self.app_started = app;
        self.daemon_started = daemon;
        self
    }

    pub fn released_by(mut self, team: Option<String>) -> SwapPlan {
        self.release_team = team;
        self
    }

    pub fn team_check(&self, staged: Option<&str>) -> Result<(), String> {
        sign::same_team(self.release_team.as_deref(), staged)
    }

    pub fn sign_steps(&self) -> Vec<Step> {
        self.identity
            .iter()
            .flat_map(|id| sign::sign_calls(&self.staged, id))
            .map(Step::Run)
            .collect()
    }

    pub fn steps(&self) -> Vec<Step> {
        let mut steps = self.sign_steps();
        steps.extend([
            Step::Quiet,
            Step::StopApp,
            Step::StopDaemon,
            Step::Rename {
                from: self.installed.clone(),
                to: self.aside.clone(),
            },
            Step::Rename {
                from: self.staged.clone(),
                to: self.installed.clone(),
            },
            lsregister("-f", &self.installed),
            lsregister("-u", &self.aside),
            launch(&self.installed),
            Step::WaitDaemon(Duration::from_secs(self.deadline_secs)),
            Step::Remove(self.aside.clone()),
        ]);
        steps
    }

    pub fn rollback(&self, moved_aside: bool, moved_in: bool) -> Vec<Step> {
        let mut steps = Vec::new();
        if moved_in {
            steps.extend([
                Step::StopNew(self.installed.clone()),
                Step::Rename {
                    from: self.installed.clone(),
                    to: self.staged.clone(),
                },
            ]);
        }
        if moved_aside {
            steps.push(Step::Rename {
                from: self.aside.clone(),
                to: self.installed.clone(),
            });
            steps.push(lsregister("-f", &self.installed));
        }
        steps.push(launch(&self.installed));
        steps
    }
}

fn run_step(host: &dyn SwapHost, step: &Step) -> Result<(), String> {
    match step {
        Step::Run(argv) => host.run(argv),
        Step::Quiet => host.quiet(),
        Step::StopApp => host.stop_app(),
        Step::StopDaemon => host.stop_daemon(),
        Step::StopNew(installed) => host.stop_new(installed),
        Step::Rename { from, to } => host.rename(from, to),
        Step::WaitDaemon(within) => {
            let secs = within.as_secs();
            if host.daemon_answers(*within) {
                Ok(())
            } else {
                Err(format!("the new Notchling didn't answer within {secs} s"))
            }
        }
        Step::Remove(path) => host.remove(path),
    }
}

pub fn check(plan: &SwapPlan, host: &dyn SwapHost) -> Result<(), String> {
    if !plan.installed.is_absolute() || !plan.staged.is_absolute() {
        return Err("the update paths must be absolute".into());
    }
    if !host.exists(&plan.installed) {
        return Err("the installed Notchling wasn't found".into());
    }
    if !host.exists(&plan.staged) {
        return Err("the downloaded update wasn't found".into());
    }
    if host.exists(&plan.aside) {
        return Err("an earlier update's old copy is still there".into());
    }
    Ok(())
}

pub fn apply(plan: &SwapPlan, host: &dyn SwapHost) -> Outcome {
    if let Err(why) = check(plan, host) {
        return Outcome::Refused { why };
    }
    let team = match host.redeem(&plan.token) {
        Ok(team) => team,
        Err(why) => return Outcome::Refused { why },
    };
    if let Err(why) = host.verify(&plan.clone().released_by(team)) {
        return Outcome::Refused { why };
    }
    for step in plan.sign_steps() {
        if let Err(why) = run_step(host, &step) {
            return Outcome::Refused { why };
        }
    }
    let swap: Vec<Step> = plan.steps().split_off(plan.sign_steps().len());
    let mut stopped = false;
    let mut moved_aside = false;
    let mut moved_in = false;
    for step in &swap {
        if let Step::Remove(_) = step {
            let _ = run_step(host, step);
            return Outcome::Installed {
                version: plan.to.clone(),
            };
        }
        if matches!(step, Step::StopApp | Step::StopDaemon) {
            stopped = true;
        }
        if let Err(why) = run_step(host, step) {
            if !stopped {
                return Outcome::Refused { why };
            }
            return roll_back(plan, host, moved_aside, moved_in, why);
        }
        match step {
            Step::Rename { to, .. } if *to == plan.aside => moved_aside = true,
            Step::Rename { to, .. } if *to == plan.installed => moved_in = true,
            _ => {}
        }
    }
    Outcome::Installed {
        version: plan.to.clone(),
    }
}

fn roll_back(
    plan: &SwapPlan,
    host: &dyn SwapHost,
    moved_aside: bool,
    moved_in: bool,
    why: String,
) -> Outcome {
    let mut failed = None;
    for step in plan.rollback(moved_aside, moved_in) {
        let needed = matches!(step, Step::Rename { .. });
        if let Err(e) = run_step(host, &step) {
            if needed {
                failed = Some(e);
                break;
            }
        }
    }
    match failed {
        None => Outcome::RolledBack { why },
        Some(e) => Outcome::Broken {
            why: format!("{why}; putting the old one back failed: {e}"),
            undo: plan.aside.to_string_lossy().into_owned(),
        },
    }
}
