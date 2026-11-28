use crate::acting_ops::now_ms;
use crate::bots_recipe::CancelToken;
use crate::bots_review_ports::{ReviewError, ReviewRequest, Reviewed, Reviewer};
use notchling_engine::bots::review::{self, Meta};
use notchling_engine::catalog::roles::Roles;
use notchling_engine::delegate::command::{self, Context};
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::role_models;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub const ROLE: &str = "review";
pub const TIMEOUT_SECS: u64 = 900;
pub const DEFAULT_WAIT_MS: i64 = 60 * 60_000;
const WATCH_EVERY: Duration = Duration::from_secs(1);

pub struct RealReviewer {
    folders: Folders,
    work_dir: PathBuf,
}

impl RealReviewer {
    pub fn new(folders: Folders, work_dir: PathBuf) -> RealReviewer {
        RealReviewer { folders, work_dir }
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
        secs += digits.parse::<i64>().ok()? * per;
        rest = tail[1..].trim_start();
    }
    Some(
        now + if secs > 0 {
            secs * 1000
        } else {
            DEFAULT_WAIT_MS
        },
    )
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

impl RealReviewer {
    fn pick(&self, stop: &Arc<AtomicBool>) -> Option<(String, String, String)> {
        let deps = real::deps(&self.folders, stop.clone());
        let roles = Roles::load(deps.catalog_file.as_deref());
        role_models::find(ROLE, &roles, &deps)
            .picks
            .first()
            .cloned()
    }
}

impl Reviewer for RealReviewer {
    fn tool(&self) -> Option<String> {
        self.pick(&Arc::new(AtomicBool::new(false)))
            .map(|(tool, _, _)| tool)
    }

    fn review(
        &self,
        request: &ReviewRequest,
        cancel: &CancelToken,
    ) -> Result<Reviewed, ReviewError> {
        let stop = Arc::new(AtomicBool::new(false));
        let Some((tool, model, effort)) = self.pick(&stop) else {
            return Err(ReviewError::NoPick);
        };
        std::fs::create_dir_all(&self.work_dir).map_err(|_| ReviewError::Failed)?;
        let prompt_file = self
            .work_dir
            .join(format!("prompt-{}.txt", std::process::id()));
        let meta = Meta {
            repo: &request.repo,
            number: request.number,
            head_sha: &request.head_sha,
            base_ref: &request.base_ref,
            title: &request.title,
            body: &request.body,
        };
        std::fs::write(&prompt_file, review::prompt(&meta, &request.diff))
            .map_err(|_| ReviewError::Failed)?;
        let mut args = vec![tool, "--model".to_string(), model.clone()];
        if !effort.is_empty() {
            args.extend(["--effort".to_string(), effort]);
        }
        args.extend([
            "--folder".to_string(),
            self.work_dir.to_string_lossy().into_owned(),
            "--timeout".to_string(),
            TIMEOUT_SECS.to_string(),
            "--json".to_string(),
            "--prompt-file".to_string(),
            prompt_file.to_string_lossy().into_owned(),
        ]);
        let ctx = Context {
            cwd: &self.work_dir,
            home: Some(&self.folders.home),
            depth: None,
            record: None,
        };
        let deps = real::deps(&self.folders, stop.clone());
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
