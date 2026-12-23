use crate::acting_ops::now_ms;
use crate::bots_recipe::CancelToken;
pub use crate::bots_review_ports::Pick;
use crate::bots_review_ports::{Delegate, ReviewError, ReviewRequest, Reviewed, Reviewer};
use notchling_engine::catalog::roles::Roles;
use notchling_engine::delegate::command::{self, Context};
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::quota;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::role_models;
use notchling_work::bots::review::{self, Meta};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const ROLE: &str = "review";
pub const TOOL: &str = "agy";
pub const TIMEOUT_SECS: u64 = 900;
pub const DEFAULT_WAIT_MS: i64 = 60 * 60_000;
pub const MAX_WAIT_MS: i64 = 8 * 86_400_000;
pub const PICK_TTL: Duration = Duration::from_secs(600);
const WATCH_EVERY: Duration = Duration::from_secs(1);
const MAX_NOTE: usize = 200;
const EMPTY_FOLDER: &str = "empty";
const PROMPT_FILE: &str = "prompt.txt";

pub type MakeDeps = Arc<dyn Fn(Arc<AtomicBool>) -> Deps + Send + Sync>;

pub struct RealReviewer {
    folders: Folders,
    make: MakeDeps,
    work_root: PathBuf,
    picks: Mutex<Option<(Instant, Vec<Pick>)>>,
    note: Mutex<Option<String>>,
}

impl RealReviewer {
    pub fn new(folders: Folders, work_root: PathBuf) -> RealReviewer {
        sweep(&work_root);
        let made = folders.clone();
        let make: MakeDeps = Arc::new(move |stop| real::deps(&made, stop));
        RealReviewer::with_deps(folders, make, work_root)
    }

    pub fn with_deps(folders: Folders, make: MakeDeps, work_root: PathBuf) -> RealReviewer {
        RealReviewer {
            folders,
            make,
            work_root,
            picks: Mutex::new(None),
            note: Mutex::new(None),
        }
    }
}

pub fn resets_at_of(error: &str, now: i64) -> Option<i64> {
    if !error.contains("can't run now") {
        return None;
    }
    let lower = error.to_lowercase();
    let mut secs = 0i64;
    let mut rest = lower
        .find("resets in ")
        .map_or("", |at| lower[at + "resets in ".len()..].trim_start());
    loop {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            break;
        }
        let tail = &rest[digits.len()..];
        let per = match tail.chars().next() {
            Some('d') => 86_400,
            Some('h') => 3_600,
            Some('m') => 60,
            Some('s') => 1,
            _ => break,
        };
        secs = secs.saturating_add(digits.parse::<i64>().ok()?.saturating_mul(per));
        rest = tail[1..].trim_start();
    }
    let wait = if secs > 0 {
        secs.saturating_mul(1000).min(MAX_WAIT_MS)
    } else {
        DEFAULT_WAIT_MS
    };
    Some(now + wait)
}

fn reply_of(text: &str) -> Option<(String, Option<String>)> {
    let value: serde_json::Value = serde_json::from_str(text.lines().last()?).ok()?;
    let reply = value.get("reply")?.as_str()?.to_string();
    let error = value
        .get("error")
        .and_then(|e| e.as_str())
        .map(str::to_string);
    Some((reply, error))
}

pub fn confine(mut deps: Deps) -> Deps {
    deps.reply_limits = false;
    deps.tools_off = true;
    deps.agy_trust = None;
    deps
}

pub fn confine_for(_tool: &str, deps: Deps) -> Deps {
    confine(deps)
}

pub fn keeps_tools_off(tool: &str) -> bool {
    tool == TOOL || crate::bots_verify_repro::real::enforces_tools_off(tool)
}

pub fn without_writer(picks: &[Pick], writer_model: &str) -> Option<Pick> {
    picks
        .iter()
        .find(|(_, model, _)| !model.eq_ignore_ascii_case(writer_model))
        .cloned()
}

pub fn only_agy(picks: &[Pick]) -> Option<Pick> {
    picks.iter().find(|(tool, _, _)| tool == TOOL).cloned()
}

pub fn review_order(picks: &[Pick]) -> Vec<Pick> {
    let mut order: Vec<Pick> = only_agy(picks).into_iter().collect();
    for pick in picks {
        if keeps_tools_off(&pick.0) && !order.iter().any(|(tool, _, _)| tool == &pick.0) {
            order.push(pick.clone());
        }
    }
    order
}

pub fn final_error(errors: &[ReviewError]) -> ReviewError {
    errors
        .iter()
        .filter_map(|e| match e {
            ReviewError::Limit { resets_at } | ReviewError::ReplyLimit { resets_at } => {
                Some((*resets_at, e))
            }
            _ => None,
        })
        .min_by_key(|(resets_at, _)| *resets_at)
        .map(|(_, e)| e.clone())
        .unwrap_or(ReviewError::Failed)
}

pub fn falls_back(error: &ReviewError) -> bool {
    matches!(
        error,
        ReviewError::Failed | ReviewError::Limit { .. } | ReviewError::ReplyLimit { .. }
    )
}

pub fn failure_of(out: &str) -> String {
    let why = match reply_of(out) {
        Some((_, Some(error))) => error,
        Some((_, None)) => "its reply could not be read".to_string(),
        None => "it did not start or gave no reply".to_string(),
    };
    why.chars().take(MAX_NOTE).collect()
}

pub fn fallback_note(tried: &[String], used: Option<&Pick>) -> Option<String> {
    if tried.is_empty() {
        return None;
    }
    let used = used.map_or("no other tool worked".to_string(), |(tool, model, _)| {
        format!("used {tool} {model}")
    });
    Some(format!("{}; {used}", tried.join("; ")))
}

pub fn delegate_args(pick: &Pick, folder: &Path, prompt_file: &Path) -> Vec<String> {
    let (tool, model, effort) = pick;
    let mut args = vec![tool.clone(), "--model".to_string(), model.clone()];
    if !effort.is_empty() {
        args.extend(["--effort".to_string(), effort.clone()]);
    }
    args.extend([
        "--folder".to_string(),
        folder.to_string_lossy().into_owned(),
        "--timeout".to_string(),
        TIMEOUT_SECS.to_string(),
        "--json".to_string(),
        "--prompt-file".to_string(),
        prompt_file.to_string_lossy().into_owned(),
    ]);
    args
}

impl RealReviewer {
    fn resolve(&self, stop: &Arc<AtomicBool>) -> Vec<Pick> {
        let deps = (self.make)(stop.clone());
        let roles = Roles::load(deps.catalog_file.as_deref());
        review_order(&role_models::find(ROLE, &roles, &deps).picks)
    }

    fn picks_in_order(&self, stop: &Arc<AtomicBool>) -> Vec<Pick> {
        let mut cached = self.picks.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, picks)) = cached.as_ref() {
            if at.elapsed() < PICK_TTL {
                return picks.clone();
            }
        }
        let picks = self.resolve(stop);
        *cached = Some((Instant::now(), picks.clone()));
        picks
    }

    fn pick(&self, stop: &Arc<AtomicBool>) -> Option<Pick> {
        self.picks_in_order(stop).into_iter().next()
    }

    fn keep_note(&self, note: Option<String>) {
        *self.note.lock().unwrap_or_else(|e| e.into_inner()) = note;
    }

    fn run_dir(&self) -> Option<RunDir> {
        let token = review::fence_token()?;
        RunDir::create(&self.work_root, &token)
    }
}

pub struct RunDir {
    root: PathBuf,
}

impl RunDir {
    pub fn create(base: &Path, name: &str) -> Option<RunDir> {
        ensure_base(base)?;
        let root = base.join(name);
        make_private(&root)?;
        let dir = RunDir { root };
        make_private(&dir.empty())?;
        Some(dir)
    }

    pub fn empty(&self) -> PathBuf {
        self.root.join(EMPTY_FOLDER)
    }

    pub fn prompt(&self) -> PathBuf {
        self.root.join(PROMPT_FILE)
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg(unix)]
fn owned(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.uid() == crate::layout::current_uid()
}

#[cfg(not(unix))]
fn owned(_meta: &std::fs::Metadata) -> bool {
    true
}

pub fn sweep(base: &Path) {
    let Ok(meta) = std::fs::symlink_metadata(base) else {
        return;
    };
    if !meta.is_dir() || !owned(&meta) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(found) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let _ = if found.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
    }
}

#[cfg(unix)]
fn make_private(path: &Path) -> Option<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path).ok()
}

#[cfg(not(unix))]
fn make_private(path: &Path) -> Option<()> {
    std::fs::create_dir(path).ok()
}

#[cfg(unix)]
fn ensure_base(base: &Path) -> Option<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    if let Some(parent) = base.parent() {
        std::fs::create_dir_all(parent).ok()?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(base) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(_) => return None,
    }
    let meta = std::fs::symlink_metadata(base).ok()?;
    if !meta.is_dir() || meta.uid() != crate::layout::current_uid() {
        return None;
    }
    if meta.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(base, std::fs::Permissions::from_mode(0o700)).ok()?;
    }
    Some(())
}

#[cfg(not(unix))]
fn ensure_base(base: &Path) -> Option<()> {
    std::fs::create_dir_all(base).ok()
}

impl RealReviewer {
    fn run_model(
        &self,
        pick: &Pick,
        prompt: &str,
        cancel: &CancelToken,
    ) -> Result<String, ReviewError> {
        let stop = Arc::new(AtomicBool::new(false));
        let Some(dir) = self.run_dir() else {
            return Err(ReviewError::Failed);
        };
        let (empty, prompt_file) = (dir.empty(), dir.prompt());
        std::fs::write(&prompt_file, prompt).map_err(|_| ReviewError::Failed)?;
        let args = delegate_args(pick, &empty, &prompt_file);
        let ctx = Context {
            cwd: &empty,
            home: Some(&self.folders.home),
            depth: None,
            record: None,
        };
        let deps = confine_for(&pick.0, (self.make)(stop.clone()));
        let done = AtomicBool::new(false);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while !done.load(Ordering::SeqCst) {
                    if cancel.wait(WATCH_EVERY) {
                        stop.store(true, Ordering::SeqCst);
                        break;
                    }
                }
            });
            command::run(&args, &ctx, deps, &mut out, &mut err);
            done.store(true, Ordering::SeqCst);
        });
        drop(dir);
        if cancel.is_cancelled() {
            return Err(ReviewError::Cancelled);
        }
        Ok(String::from_utf8_lossy(&out).into_owned())
    }
}

impl Delegate for RealReviewer {
    fn picks(&self, role: &str) -> Vec<Pick> {
        let deps = (self.make)(Arc::new(AtomicBool::new(false)));
        let roles = Roles::load(deps.catalog_file.as_deref());
        role_models::find(role, &roles, &deps).picks
    }

    fn ask(&self, pick: &Pick, prompt: &str, cancel: &CancelToken) -> Result<String, ReviewError> {
        let text = self.run_model(pick, prompt, cancel)?;
        reply_text(&text, now_ms())
    }
}

impl Reviewer for RealReviewer {
    fn tool(&self) -> Option<String> {
        let first = self.pick(&Arc::new(AtomicBool::new(false)));
        Some(first.map_or_else(|| TOOL.to_string(), |(tool, _, _)| tool))
    }

    fn ready(&self) -> bool {
        self.pick(&Arc::new(AtomicBool::new(false))).is_some()
    }

    fn take_note(&self) -> Option<String> {
        self.note.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        let stop = Arc::new(AtomicBool::new(false));
        let picks = self.picks_in_order(&stop);
        if picks.is_empty() {
            return Err(ReviewError::NoPick);
        }
        let meta = Meta {
            repo: &request.repo,
            number: request.number,
            head_sha: &request.head_sha,
            base_ref: &request.base_ref,
            title: &request.title,
            body: &request.body,
        };
        let Some(text) = review::prompt_ruled(&meta, &request.diff, request.rules.as_deref())
        else {
            return Err(ReviewError::Failed);
        };
        let mut tried: Vec<String> = Vec::new();
        let mut failed: Vec<ReviewError> = Vec::new();
        for pick in &picks {
            let result = match self.run_model(pick, &text, cancel) {
                Ok(out) => {
                    interpret(&out, pick.1.clone(), now_ms()).map_err(|e| (e, failure_of(&out)))
                }
                Err(e) => Err((e, "it did not start".to_string())),
            };
            match result {
                Ok(done) => {
                    self.keep_note(fallback_note(&tried, Some(pick)));
                    return Ok(done);
                }
                Err((e, why)) if falls_back(&e) => {
                    tried.push(format!("{} {} failed: {why}", pick.0, pick.1));
                    failed.push(e);
                }
                Err((e, _)) => {
                    self.keep_note(fallback_note(&tried, None));
                    return Err(e);
                }
            }
        }
        self.keep_note(fallback_note(&tried, None));
        Err(final_error(&failed))
    }
}

pub fn reply_text(text: &str, now: i64) -> Result<String, ReviewError> {
    let Some((reply, error)) = reply_of(text) else {
        return Err(ReviewError::Failed);
    };
    if let Some(error) = error {
        return Err(match resets_at_of(&error, now) {
            Some(resets_at) => ReviewError::Limit { resets_at },
            None => ReviewError::Failed,
        });
    }
    Ok(reply)
}

pub fn interpret(text: &str, model: String, now: i64) -> Result<Reviewed, ReviewError> {
    let reply = reply_text(text, now)?;
    match review::parse(&reply) {
        Ok(findings) => Ok(Reviewed { findings, model }),
        Err(review::ParseError::NotJson) if quota::detect(&reply).is_some() => {
            Err(ReviewError::ReplyLimit {
                resets_at: now + DEFAULT_WAIT_MS,
            })
        }
        Err(_) => Err(ReviewError::Unparsable),
    }
}

#[cfg(test)]
#[path = "review_real_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "review_fallback_tests.rs"]
mod fallback_tests;
