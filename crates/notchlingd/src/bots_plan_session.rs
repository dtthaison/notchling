use crate::bots_recipe::CancelToken;
use notchling_engine::bots::plan_fence::{file_name, BotFence, FENCE_DIR};
use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FENCE_KEEP_MS: i64 = 86_400_000;
pub const TOOL: &str = "claude";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanStart {
    pub run: String,
    pub item: String,
    pub folder: PathBuf,
    pub model: String,
    pub effort: String,
    pub tools: Vec<String>,
    pub commands: Vec<String>,
    pub hook_command: String,
    pub expires_at: i64,
    pub write: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub job: String,
    pub session: String,
    pub pid: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    Cancelled,
    Limit { resets_at: i64 },
    NoSession,
    Refused,
    Failed { reason: Option<String> },
}

impl PlanError {
    pub const FAILED: PlanError = PlanError::Failed { reason: None };
}

pub trait PlanSession: Send + Sync {
    fn open(&self, start: &PlanStart, cancel: &CancelToken) -> Result<Opened, PlanError>;

    fn send(&self, opened: &Opened, text: &str) -> Result<(), PlanError>;

    fn alive(&self, opened: &Opened) -> bool;

    fn stop(&self, opened: &Opened);

    fn limit_hit(&self, _opened: &Opened) -> Option<i64> {
        None
    }
}

pub struct FenceDir {
    dir: PathBuf,
}

impl FenceDir {
    pub fn new(data: &Path) -> FenceDir {
        FenceDir {
            dir: data.join(FENCE_DIR),
        }
    }

    pub fn path(&self, run: &str) -> Option<PathBuf> {
        Some(self.dir.join(file_name(run)?))
    }

    pub fn write(&self, fence: &BotFence) -> std::io::Result<()> {
        let target = self
            .path(&fence.run)
            .ok_or_else(|| std::io::Error::other("a run name that is not a file name"))?;
        if BotFence::parse(&fence.to_bytes()).is_none() {
            return Err(std::io::Error::other(
                "a fence the hook could not read back",
            ));
        }
        make_private_dir(&self.dir)?;
        let tmp = self.dir.join(format!(".{}.tmp", fence.run));
        let _ = std::fs::remove_file(&tmp);
        {
            let mut file = create_private(&tmp)?;
            file.write_all(&fence.to_bytes())?;
            file.sync_all()?;
        }
        std::fs::rename(&tmp, &target)
    }

    pub fn exists(&self, run: &str) -> bool {
        self.path(run)
            .is_some_and(|p| std::fs::symlink_metadata(p).is_ok())
    }

    pub fn remove(&self, run: &str) {
        if let Some(path) = self.path(run) {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn sweep(&self, now: i64, live: &dyn Fn(&str) -> bool) -> usize {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return 0;
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            if live(stem) {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let old = match BotFence::parse(&bytes) {
                Some(fence) => fence.expires.saturating_add(FENCE_KEEP_MS) <= now,
                None => std::fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age.as_millis() as i64 >= FENCE_KEEP_MS),
            };
            if old && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}

#[cfg(unix)]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if dir.is_dir() {
        return std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(not(unix))]
fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

#[cfg(unix)]
pub(crate) fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
pub(crate) fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

pub fn fence_for(start: &PlanStart, opened: &Opened, root: &str) -> BotFence {
    BotFence {
        session: opened.session.clone(),
        run: start.run.clone(),
        root: root.to_string(),
        tools: start.tools.clone(),
        commands: start.commands.clone(),
        expires: start.expires_at,
        write: start.write,
    }
}

pub fn begin(
    port: &dyn PlanSession,
    fences: &FenceDir,
    bind: &dyn Fn(&str, &str, Option<u32>) -> bool,
    start: &PlanStart,
    brief: &str,
    cancel: &CancelToken,
) -> Result<Opened, PlanError> {
    if cancel.is_cancelled() {
        return Err(PlanError::Cancelled);
    }
    let root = std::fs::canonicalize(&start.folder)
        .ok()
        .and_then(|p| p.to_str().map(String::from))
        .ok_or(PlanError::FAILED)?;
    let opened = port.open(start, cancel)?;
    let stop = |error: PlanError| {
        port.stop(&opened);
        error
    };
    if !bind(&opened.session, TOOL, opened.pid) {
        return Err(stop(PlanError::FAILED));
    }
    if fences.write(&fence_for(start, &opened, &root)).is_err() {
        return Err(stop(PlanError::FAILED));
    }
    if cancel.is_cancelled() {
        return Err(stop(PlanError::Cancelled));
    }
    port.send(&opened, brief).map_err(stop)?;
    Ok(opened)
}

pub struct FakePlanSession {
    opens: Mutex<VecDeque<Result<Opened, PlanError>>>,
    sends: Mutex<VecDeque<Result<(), PlanError>>>,
    events: Mutex<Vec<String>>,
    sent: Mutex<Vec<String>>,
    starts: Mutex<Vec<PlanStart>>,
    fences: Option<FenceDir>,
    alive: Mutex<bool>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl FakePlanSession {
    pub fn new(opens: Vec<Result<Opened, PlanError>>) -> FakePlanSession {
        FakePlanSession {
            opens: Mutex::new(opens.into()),
            sends: Mutex::new(VecDeque::new()),
            events: Mutex::new(Vec::new()),
            sent: Mutex::new(Vec::new()),
            starts: Mutex::new(Vec::new()),
            fences: None,
            alive: Mutex::new(true),
        }
    }

    pub fn watching(mut self, fences: FenceDir) -> FakePlanSession {
        self.fences = Some(fences);
        self
    }

    pub fn failing_send(self, errors: Vec<Result<(), PlanError>>) -> FakePlanSession {
        *lock(&self.sends) = errors.into();
        self
    }

    pub fn set_alive(&self, alive: bool) {
        *lock(&self.alive) = alive;
    }

    pub fn events(&self) -> Vec<String> {
        lock(&self.events).clone()
    }

    pub fn sent(&self) -> Vec<String> {
        lock(&self.sent).clone()
    }

    pub fn starts(&self) -> Vec<PlanStart> {
        lock(&self.starts).clone()
    }

    fn last_run(&self) -> String {
        lock(&self.starts)
            .last()
            .map(|s| s.run.clone())
            .unwrap_or_default()
    }
}

impl PlanSession for FakePlanSession {
    fn open(&self, start: &PlanStart, _cancel: &CancelToken) -> Result<Opened, PlanError> {
        lock(&self.events).push("open".to_string());
        lock(&self.starts).push(start.clone());
        lock(&self.opens)
            .pop_front()
            .unwrap_or(Err(PlanError::FAILED))
    }

    fn send(&self, _opened: &Opened, text: &str) -> Result<(), PlanError> {
        let fenced = self
            .fences
            .as_ref()
            .is_some_and(|f| f.exists(&self.last_run()));
        lock(&self.events).push(format!("send fence={fenced}"));
        lock(&self.sent).push(text.to_string());
        lock(&self.sends).pop_front().unwrap_or(Ok(()))
    }

    fn alive(&self, _opened: &Opened) -> bool {
        *lock(&self.alive)
    }

    fn stop(&self, _opened: &Opened) {
        lock(&self.events).push("stop".to_string());
    }
}

#[cfg(test)]
#[path = "bots_plan_session_tests.rs"]
mod tests;
