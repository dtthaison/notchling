use crate::bots_plan_session::{create_private, Opened, PlanError, PlanSession, PlanStart};
use crate::bots_recipe::CancelToken;
use crate::outbox_ops::{OutboxOps, SendArgs, NO_SESSION};
use notchling_engine::control::{job_id_in_launch_output, Command, Launcher};
use notchling_engine::install::{bot_hook_command, hook_program};
use notchling_engine::outbox::Via;
use notchling_engine::pages::clock::local_offset_secs;
use notchling_engine::transcript::errors::limit_hit_in_file;
use notchling_engine::transcript::limit_reset::reset_secs;
use notchling_locale as t;
use notchling_work::bots::plan_fence::session_name_ok;
use notchling_work::bots::plan_reader::{settings_json_for, start_args_for, Grant, ReaderStart};
use serde_json::Value;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const START_TIMEOUT: Duration = Duration::from_secs(60);
pub const STOP_TIMEOUT: Duration = Duration::from_secs(60);
pub const ID_TRIES: u32 = 40;
pub const SEND_TRIES: u32 = 20;
pub const POLL_MS: u64 = 250;
pub const SETTINGS_FILE: &str = "settings.json";
pub const LIMIT_WATCH_TRIES: u32 = 16;
pub const LIMIT_FALLBACK_SECS: i64 = 1_800;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessengerError {
    NoSession,
    Failed,
}

pub trait Messenger: Send + Sync {
    fn send(&self, job: &str, text: &str) -> Result<(), MessengerError>;
}

impl Messenger for OutboxOps {
    fn send(&self, job: &str, text: &str) -> Result<(), MessengerError> {
        let args = SendArgs {
            id: job.to_string(),
            text: text.to_string(),
            clear_box: false,
            options: None,
            via: Via::Agent,
        };
        match OutboxOps::send(self, &args) {
            Ok(_) => Ok(()),
            Err(e) if e.message == NO_SESSION => Err(MessengerError::NoSession),
            Err(_) => Err(MessengerError::Failed),
        }
    }
}

pub struct ClaudePlanSession {
    launcher: Arc<dyn Launcher>,
    messenger: Arc<dyn Messenger>,
    claude_dir: PathBuf,
    runs_dir: PathBuf,
    pause: Arc<dyn Fn(u64) + Send + Sync>,
}

impl ClaudePlanSession {
    pub fn new(
        launcher: Arc<dyn Launcher>,
        messenger: Arc<dyn Messenger>,
        claude_dir: PathBuf,
        runs_dir: PathBuf,
    ) -> ClaudePlanSession {
        ClaudePlanSession::with_pause(
            launcher,
            messenger,
            claude_dir,
            runs_dir,
            Arc::new(|ms| std::thread::sleep(Duration::from_millis(ms))),
        )
    }

    pub fn with_pause(
        launcher: Arc<dyn Launcher>,
        messenger: Arc<dyn Messenger>,
        claude_dir: PathBuf,
        runs_dir: PathBuf,
        pause: Arc<dyn Fn(u64) + Send + Sync>,
    ) -> ClaudePlanSession {
        ClaudePlanSession {
            launcher,
            messenger,
            claude_dir,
            runs_dir,
            pause,
        }
    }

    pub fn run_dir(&self, run: &str) -> Option<PathBuf> {
        session_name_ok(run).then(|| self.runs_dir.join(run))
    }

    fn write_settings(&self, start: &PlanStart) -> Result<PathBuf, PlanError> {
        check_project_settings(&start.folder)?;
        if !hook_binary_ok(&start.hook_command) {
            return Err(PlanError::FAILED);
        }
        let dir = self.run_dir(&start.run).ok_or(PlanError::FAILED)?;
        let _ = std::fs::remove_dir_all(&dir);
        make_dir(&dir).map_err(|_| PlanError::FAILED)?;
        let path = dir.join(SETTINGS_FILE);
        let command = bot_hook_command(&start.hook_command, &start.run);
        let text = serde_json::to_vec_pretty(&settings_json_for(&command, start.write))
            .map_err(|_| PlanError::FAILED)?;
        let mut file = create_private(&path).map_err(|_| PlanError::FAILED)?;
        file.write_all(&text).map_err(|_| PlanError::FAILED)?;
        file.sync_all().map_err(|_| PlanError::FAILED)?;
        Ok(path)
    }

    pub fn start_command(&self, start: &PlanStart, settings: &Path) -> Command {
        let tools: Vec<&str> = start.tools.iter().map(String::as_str).collect();
        let commands: Vec<&str> = start.commands.iter().map(String::as_str).collect();
        let grant = Grant {
            tools: &tools,
            commands: &commands,
        };
        let name = format!(
            "{}-{}",
            if start.write { "build" } else { "plan" },
            start.item
        );
        let settings = settings.to_string_lossy();
        let mut args = start_args_for(
            &ReaderStart {
                model: &start.model,
                effort: &start.effort,
                name: &name,
                settings_path: &settings,
                session_id: None,
            },
            &grant,
            start.write,
        );
        args.push("--bg".to_string());
        Command::from_args("claude", &args)
            .in_dir(&start.folder.to_string_lossy())
            .for_config_dir(None)
    }

    fn state_session(&self, job: &str) -> Option<String> {
        let path = self.claude_dir.join("jobs").join(job).join("state.json");
        let state: Value = notchling_engine::sessions::jobs::parse_object(&read_small(&path)?)?;
        let id = state.get("sessionId")?.as_str()?;
        session_name_ok(id).then(|| id.to_string())
    }

    fn pid_of(&self, session: &str) -> Option<u32> {
        let entries = std::fs::read_dir(self.claude_dir.join("sessions")).ok()?;
        entries.flatten().find_map(|entry| {
            let value: Value =
                notchling_engine::sessions::jobs::parse_object(&read_small(&entry.path())?)?;
            (value.get("sessionId")?.as_str()? == session)
                .then(|| {
                    value
                        .get("pid")?
                        .as_u64()
                        .and_then(|p| u32::try_from(p).ok())
                })
                .flatten()
        })
    }

    fn transcript_of(&self, session: &str) -> Option<PathBuf> {
        let name = format!("{session}.jsonl");
        let folders = std::fs::read_dir(self.claude_dir.join("projects")).ok()?;
        folders
            .flatten()
            .map(|f| f.path().join(&name))
            .find(|p| p.is_file())
    }

    fn limit_at(&self, session: &str) -> Option<i64> {
        let path = self.transcript_of(session)?;
        let hit = limit_hit_in_file(path.to_str()?)?;
        let now = crate::acting_ops::now_ms();
        let at = hit.at.map_or(now / 1000, |at| at.floor() as i64);
        let resets_at = reset_secs(&hit.text, at, local_offset_secs)
            .map_or(now + LIMIT_FALLBACK_SECS * 1000, |secs| {
                secs.saturating_mul(1000)
            });
        Some(resets_at.max(now))
    }

    fn watch_limit(&self, opened: &Opened) -> Result<(), PlanError> {
        for _ in 0..LIMIT_WATCH_TRIES {
            if let Some(resets_at) = self.limit_at(&opened.session) {
                return Err(PlanError::Limit { resets_at });
            }
            (self.pause)(POLL_MS);
        }
        Ok(())
    }

    fn stop_job(&self, job: &str) {
        let command = Command::new(&["claude", "stop", job]).for_config_dir(None);
        let by = crate::control_stops::StopBy::Bot { name: None };
        let _ =
            crate::control_stops::with_stopper(by, || self.launcher.run(&command, STOP_TIMEOUT));
    }
}

pub fn hook_binary_ok(command: &str) -> bool {
    hook_program(command)
        .map(PathBuf::from)
        .is_some_and(|p| p.is_absolute() && p.is_file())
}

fn check_project_settings(root: &Path) -> Result<(), PlanError> {
    let unreadable = |name| PlanError::Failed {
        reason: Some(t::inbox::bots_plan_settings_unreadable(name)),
    };
    match std::fs::symlink_metadata(root.join(".claude")) {
        Ok(meta) if meta.is_dir() => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        _ => return Err(unreadable(".claude")),
    }
    for name in [".claude/settings.json", ".claude/settings.local.json"] {
        let path = root.join(name);
        let unreadable = || unreadable(name);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {}
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            _ => return Err(unreadable()),
        }
        let bytes = read_small(&path).ok_or_else(unreadable)?;
        let settings = notchling_engine::sessions::jobs::parse_object(&bytes)
            .and_then(|v| v.as_object().cloned())
            .ok_or_else(unreadable)?;
        let setting = if settings
            .get("permissions")
            .and_then(|p| p.get("allow"))
            .is_some()
        {
            Some("permissions.allow")
        } else {
            ["hooks", "disableAllHooks", "env", "enabledPlugins"]
                .into_iter()
                .find(|key| settings.contains_key(*key))
        };
        if let Some(setting) = setting {
            return Err(PlanError::Failed {
                reason: Some(t::inbox::bots_plan_settings_unsafe(name, setting)),
            });
        }
    }
    Ok(())
}

fn read_small(path: &Path) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    const MAX_BYTES: usize = 256 * 1024;
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_BYTES).then_some(bytes)
}

#[cfg(unix)]
fn make_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn make_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

impl PlanSession for ClaudePlanSession {
    fn open(&self, start: &PlanStart, cancel: &CancelToken) -> Result<Opened, PlanError> {
        let settings = self.write_settings(start)?;
        let command = self.start_command(start, &settings);
        let out = self
            .launcher
            .run(&command, START_TIMEOUT)
            .map_err(|_| PlanError::FAILED)?;
        let job = job_id_in_launch_output(&out.combined()).ok_or(PlanError::FAILED)?;
        for _ in 0..ID_TRIES {
            if let Some(session) = self.state_session(&job) {
                let pid = self.pid_of(&session);
                return Ok(Opened { job, session, pid });
            }
            if cancel.wait(Duration::from_millis(POLL_MS)) {
                self.stop_job(&job);
                return Err(PlanError::Cancelled);
            }
        }
        self.stop_job(&job);
        Err(PlanError::NoSession)
    }

    fn send(&self, opened: &Opened, text: &str) -> Result<(), PlanError> {
        for _ in 0..SEND_TRIES {
            match self.messenger.send(&opened.job, text) {
                Ok(()) => return self.watch_limit(opened),
                Err(MessengerError::NoSession) => (self.pause)(POLL_MS),
                Err(MessengerError::Failed) => return Err(PlanError::FAILED),
            }
        }
        Err(PlanError::NoSession)
    }

    fn limit_hit(&self, opened: &Opened) -> Option<i64> {
        self.limit_at(&opened.session)
    }

    fn alive(&self, opened: &Opened) -> bool {
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        if let Some(pid) = opened.pid {
            return crate::process_facts::start_time(pid).is_some();
        }
        self.state_session(&opened.job).is_some()
    }

    fn stop(&self, opened: &Opened) {
        self.stop_job(&opened.job);
    }
}

#[cfg(test)]
#[path = "plan_session_real_tests.rs"]
mod tests;
