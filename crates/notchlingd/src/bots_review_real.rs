use crate::acting_ops::now_ms;
use crate::bots_recipe::CancelToken;
use crate::bots_review_ports::{ReviewError, ReviewRequest, Reviewed, Reviewer};
use notchling_engine::bots::review::{self, Meta};
use notchling_engine::catalog::roles::Roles;
use notchling_engine::delegate::command::{self, Context};
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::role_models;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const ROLE: &str = "review";
pub const TOOL: &str = "agy";
pub const TIMEOUT_SECS: u64 = 900;
pub const DEFAULT_WAIT_MS: i64 = 60 * 60_000;
pub const MAX_WAIT_MS: i64 = 8 * 86_400_000;
pub const PICK_TTL: Duration = Duration::from_secs(600);
const WATCH_EVERY: Duration = Duration::from_secs(1);
const EMPTY_FOLDER: &str = "empty";
const PROMPT_FOLDER: &str = "prompts";

pub type Pick = (String, String, String);

pub type MakeDeps = Arc<dyn Fn(Arc<AtomicBool>) -> Deps + Send + Sync>;

pub struct RealReviewer {
    folders: Folders,
    make: MakeDeps,
    work_root: PathBuf,
    pick: Mutex<Option<(Instant, Option<Pick>)>>,
    runs: AtomicU64,
}

impl RealReviewer {
    pub fn new(folders: Folders, work_root: PathBuf) -> RealReviewer {
        let made = folders.clone();
        let make: MakeDeps = Arc::new(move |stop| real::deps(&made, stop));
        RealReviewer::with_deps(folders, make, work_root)
    }

    pub fn with_deps(folders: Folders, make: MakeDeps, work_root: PathBuf) -> RealReviewer {
        RealReviewer {
            folders,
            make,
            work_root,
            pick: Mutex::new(None),
            runs: AtomicU64::new(0),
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

pub fn only_agy(picks: &[Pick]) -> Option<Pick> {
    picks.iter().find(|(tool, _, _)| tool == TOOL).cloned()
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
    fn resolve(&self, stop: &Arc<AtomicBool>) -> Option<Pick> {
        let deps = (self.make)(stop.clone());
        let roles = Roles::load(deps.catalog_file.as_deref());
        only_agy(&role_models::find(ROLE, &roles, &deps).picks)
    }

    fn pick(&self, stop: &Arc<AtomicBool>) -> Option<Pick> {
        let mut cached = self.pick.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, pick)) = cached.as_ref() {
            if at.elapsed() < PICK_TTL {
                return pick.clone();
            }
        }
        let pick = self.resolve(stop);
        *cached = Some((Instant::now(), pick.clone()));
        pick
    }

    fn folders_ready(&self) -> Option<(PathBuf, PathBuf)> {
        let empty = self.work_root.join(EMPTY_FOLDER);
        let prompts = self.work_root.join(PROMPT_FOLDER);
        std::fs::create_dir_all(&empty).ok()?;
        std::fs::create_dir_all(&prompts).ok()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                std::fs::set_permissions(&self.work_root, std::fs::Permissions::from_mode(0o700));
        }
        Some((empty, prompts))
    }

    fn prompt_path(&self, prompts: &Path) -> PathBuf {
        let n = self.runs.fetch_add(1, Ordering::SeqCst);
        prompts.join(format!(
            "prompt-{}-{n}-{}.txt",
            std::process::id(),
            now_ms()
        ))
    }
}

impl Reviewer for RealReviewer {
    fn tool(&self) -> Option<String> {
        Some(TOOL.to_string())
    }

    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        let stop = Arc::new(AtomicBool::new(false));
        let Some(pick) = self.pick(&stop) else {
            return Err(ReviewError::NoPick);
        };
        let model = pick.1.clone();
        let Some((empty, prompts)) = self.folders_ready() else {
            return Err(ReviewError::Failed);
        };
        let meta = Meta {
            repo: &request.repo,
            number: request.number,
            head_sha: &request.head_sha,
            base_ref: &request.base_ref,
            title: &request.title,
            body: &request.body,
        };
        let Some(text) = review::prompt(&meta, &request.diff) else {
            return Err(ReviewError::Failed);
        };
        let prompt_file = self.prompt_path(&prompts);
        std::fs::write(&prompt_file, text).map_err(|_| ReviewError::Failed)?;
        let args = delegate_args(&pick, &empty, &prompt_file);
        let ctx = Context {
            cwd: &empty,
            home: Some(&self.folders.home),
            depth: None,
            record: None,
        };
        let deps = confine((self.make)(stop.clone()));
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
        let _ = std::fs::remove_file(&prompt_file);
        if cancel.is_cancelled() {
            return Err(ReviewError::Cancelled);
        }
        let text = String::from_utf8_lossy(&out).into_owned();
        let Some((reply, error)) = reply_of(&text) else {
            return Err(ReviewError::Failed);
        };
        if let Some(error) = error {
            return Err(match resets_at_of(&error, now_ms()) {
                Some(resets_at) => ReviewError::Limit { resets_at },
                None => ReviewError::Failed,
            });
        }
        match review::parse(&reply) {
            Ok(findings) => Ok(Reviewed { findings, model }),
            Err(_) => Err(ReviewError::Unparsable),
        }
    }
}

#[cfg(test)]
#[path = "bots_review_real_tests.rs"]
mod tests;
