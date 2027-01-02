use crate::acting_ops::now_ms;
use crate::bots_first_asks::{Decided, FirstAsks, Said};
use crate::bots_ports::LimitsGate;
use crate::bots_recipe::CancelToken;
pub use crate::bots_review_ports::Pick;
use crate::bots_review_ports::{
    open_or_first, Delegate, ReviewError, ReviewRequest, Reviewed, Reviewer,
};
use crate::bots_tool_free::{self as tool_free, Kept, REVIEWER_ROLES};
use crate::delegate_claude_seat::ClaudeCall;
use notchling_engine::catalog::roles::Roles;
use notchling_engine::delegate::command::{self, Context};
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::quota;
use notchling_engine::delegate::real::{self, Folders};
use notchling_engine::delegate::review_loop::same_model;
use notchling_engine::delegate::role_models::{self, Asked};
use notchling_engine::delegate::target::may_answer_outside_text;
use notchling_locale as t;
use notchling_work::bots::review::{self, Meta};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const ROLE: &str = "review";
pub const TIMEOUT_SECS: u64 = 900;
pub const DEFAULT_WAIT_MS: i64 = 60 * 60_000;
pub const MAX_WAIT_MS: i64 = 8 * 86_400_000;
pub const PICK_TTL: Duration = Duration::from_secs(600);
const WATCH_EVERY: Duration = Duration::from_secs(1);
const MAX_NOTE: usize = 200;
const MAX_REPLY_LIMIT_BYTES: usize = 300;
const EMPTY_FOLDER: &str = "empty";
const PROMPT_FILE: &str = "prompt.txt";

pub type MakeDeps = Arc<dyn Fn(Arc<AtomicBool>) -> Deps + Send + Sync>;
pub type RecordHit = Box<dyn FnOnce(Option<&str>, &quota::Detected, f64) -> bool + Send>;
pub type HitRecorder = Arc<dyn Fn(Tool) -> RecordHit + Send + Sync>;

pub struct RealReviewer {
    folders: Folders,
    make: MakeDeps,
    work_root: PathBuf,
    claude: Option<ClaudeCall>,
    hits: Option<HitRecorder>,
    limits: Option<Arc<dyn LimitsGate>>,
    picks: Kept,
    asks: FirstAsks,
    picked_under: Mutex<Option<String>>,
    others: Mutex<HashMap<String, (Instant, Vec<Pick>)>>,
    note: Mutex<Option<String>>,
}

impl RealReviewer {
    pub fn new(folders: Folders, work_root: PathBuf, claude: ClaudeCall) -> RealReviewer {
        sweep(&work_root);
        let made = folders.clone();
        let make: MakeDeps = Arc::new(move |stop| real::deps(&made, stop));
        RealReviewer::with_deps(folders, make, work_root).with_account(claude)
    }

    pub fn with_account(mut self, claude: ClaudeCall) -> RealReviewer {
        self.claude = Some(claude);
        self
    }

    pub fn with_hits(mut self, hits: HitRecorder) -> RealReviewer {
        self.hits = Some(hits);
        self
    }

    pub fn with_limits(mut self, limits: Arc<dyn LimitsGate>) -> RealReviewer {
        self.limits = Some(limits);
        self
    }

    pub fn with_deps(folders: Folders, make: MakeDeps, work_root: PathBuf) -> RealReviewer {
        RealReviewer {
            folders,
            make,
            work_root,
            claude: None,
            hits: None,
            limits: None,
            picks: Kept::default(),
            asks: FirstAsks::default(),
            picked_under: Mutex::new(None),
            others: Mutex::default(),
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

pub fn without_writer(picks: &[Pick], writer_model: &str) -> Option<Pick> {
    picks
        .iter()
        .find(|(_, model, _)| !same_model(model, writer_model))
        .cloned()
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
        Some((_, None)) => t::bots::review_note_tool_unreadable().to_string(),
        None => t::bots::review_note_tool_silent().to_string(),
    };
    let why = crate::search_redact::mask(&why);
    why.chars().take(MAX_NOTE).collect()
}

fn failure_of_output(out: &str, err: &str) -> String {
    if reply_of(out).is_none() {
        let masked = crate::search_redact::mask(err);
        if let Some(why) = notchling_engine::inbox::clean_reason(&masked) {
            return why.chars().take(MAX_NOTE).collect();
        }
    }
    failure_of(out)
}

pub fn fallback_note(tried: &[String], used: Option<&Pick>) -> Option<String> {
    if tried.is_empty() {
        return None;
    }
    let used = used.map_or_else(
        || t::bots::review_note_tool_nothing().to_string(),
        |(tool, model, _)| t::bots::review_note_tool_used(tool, model),
    );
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
    fn asked_in_order(&self, stop: &Arc<AtomicBool>) -> Said {
        tool_free::drop_on_new_settings(&self.picks, &self.picked_under, &self.settings_file());
        let find = || {
            let deps = (self.make)(stop.clone());
            let ask =
                |deps: &Deps| tool_free::every_tool(&REVIEWER_ROLES, deps, may_answer_outside_text);
            self.asks.asking(ROLE, &deps, ask)
        };
        self.picks.get(PICK_TTL, || self.asks.key(ROLE), find)
    }

    fn picks_in_order(&self, stop: &Arc<AtomicBool>) -> Vec<Pick> {
        self.asked_in_order(stop).plain()
    }

    fn told(&self, role: &str, pick: &Pick, new_choice: bool) -> Decided {
        let role = if new_choice { role } else { ROLE };
        let decided = self.asks.decided(Some(role), |own| own == pick);
        let asked = decided.filter(|_| new_choice).unwrap_or_else(|| Asked {
            role: Some(role.to_string()),
            ..Asked::default()
        });
        Decided {
            pick: pick.clone(),
            asked,
        }
    }

    fn settings_file(&self) -> PathBuf {
        self.folders.catalog_file.with_file_name("settings.json")
    }

    fn keep_note(&self, note: Option<String>) {
        *self.note.lock().unwrap_or_else(|e| e.into_inner()) = note;
    }

    fn begin_hit(&self, tool: &str) -> Option<RecordHit> {
        let tool = Tool::from_name(tool)?;
        self.hits.as_ref().map(|begin| begin(tool))
    }

    fn note_limit(&self, pick: &Pick, text: &str, record: Option<RecordHit>) {
        let Some(hit) = hit_of(text) else {
            return;
        };
        let Some(tool) = Tool::from_name(&pick.0) else {
            return;
        };
        let model = (!pick.1.is_empty()).then_some(pick.1.as_str());
        let now = now_ms() as f64 / 1000.0;
        if record.is_some_and(|record| record(model, &hit, now)) {
            return;
        }
        if let Some(dir) = &self.folders.quota_dir {
            let source = quota::Source {
                dir: dir.clone(),
                clock: notchling_engine::transcript::util::now_secs,
            };
            quota::mark_out(&source, tool, model, &hit);
        }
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
        role: &str,
        pick: &Pick,
        prompt: &str,
        cancel: &CancelToken,
    ) -> Result<(String, String), (ReviewError, String)> {
        let stop = Arc::new(AtomicBool::new(false));
        let Some(dir) = self.run_dir() else {
            return Err((
                ReviewError::Failed,
                t::bots::review_note_folder_failed().to_string(),
            ));
        };
        let (empty, prompt_file) = (dir.empty(), dir.prompt());
        std::fs::write(&prompt_file, prompt).map_err(|_| {
            (
                ReviewError::Failed,
                t::bots::review_note_prompt_unwritten().to_string(),
            )
        })?;
        let mut args = delegate_args(pick, &empty, &prompt_file);
        let ctx = Context {
            cwd: &empty,
            home: Some(&self.folders.home),
            depth: None,
            record: None,
        };
        let mut deps = confine_for(&pick.0, (self.make)(stop.clone()));
        let timeout = Duration::from_secs(TIMEOUT_SECS);
        let decided = self.told(role, pick, deps.new_choice);
        if deps.new_choice {
            args.extend(decided.asked.flags());
        }
        let _seat = tool_free::seat(self.claude.as_ref(), &decided, &mut deps, timeout)
            .map_err(|unseated| tool_free::refusal(unseated, now_ms()))?;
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
        if !tool_free::never_started(&out) {
            self.asks.starts();
        }
        if cancel.is_cancelled() {
            return Err((
                ReviewError::Cancelled,
                t::bots::review_note_tool_cancelled().to_string(),
            ));
        }
        Ok((
            String::from_utf8_lossy(&out).into_owned(),
            String::from_utf8_lossy(&err).into_owned(),
        ))
    }
}

impl Delegate for RealReviewer {
    fn picks(&self, role: &str) -> Vec<Pick> {
        if role == ROLE {
            return self.picks_in_order(&Arc::new(AtomicBool::new(false)));
        }
        let deps = (self.make)(Arc::new(AtomicBool::new(false)));
        let roles = Roles::load(deps.catalog_file.as_deref());
        let ask = |deps: &Deps| Said::of(role, deps, role_models::find(role, &roles, deps));
        self.asks.asking(role, &deps, ask).plain()
    }

    fn allowed(&self, pick: &Pick) -> Result<(), String> {
        tool_free::start_check(self.limits.as_ref(), pick)
    }

    fn kept_picks(&self, role: &str) -> Vec<Pick> {
        if role == ROLE {
            return self.picks(role);
        }
        let settings = tool_free::settings_key(&self.settings_file());
        let job = self.asks.key(role);
        let key = match &job {
            Some(job) => format!("{role} {settings} {job:?}"),
            None => format!("{role} {settings}"),
        };
        let mut others = self.others.lock().unwrap_or_else(|e| e.into_inner());
        others.retain(|_, (at, _)| at.elapsed() < PICK_TTL);
        others
            .entry(key)
            .or_insert_with(|| (Instant::now(), self.picks(role)))
            .1
            .clone()
    }

    fn refusals_of(&self, picks: &[Pick]) -> Option<String> {
        self.refusals_resting(picks, &|_| None)
    }

    fn refusals_resting(
        &self,
        picks: &[Pick],
        resting: &dyn Fn(&Pick) -> Option<String>,
    ) -> Option<String> {
        let file = self.settings_file();
        let cant = tool_free::CantDo {
            confine: t::bots::review_held_cant_confine(),
            model: t::bots::review_held_no_model(),
        };
        let allowed = |pick: &Pick| match resting(pick) {
            Some(why) => Err(why),
            None => self.allowed(pick),
        };
        tool_free::why_none_can(&file, picks, may_answer_outside_text, allowed, cant)
    }

    fn ask(&self, pick: &Pick, prompt: &str, cancel: &CancelToken) -> Result<String, ReviewError> {
        self.ask_as(ROLE, pick, prompt, cancel)
    }

    fn ask_as(
        &self,
        role: &str,
        pick: &Pick,
        prompt: &str,
        cancel: &CancelToken,
    ) -> Result<String, ReviewError> {
        let record = self.begin_hit(&pick.0);
        let ran = self.run_model(role, pick, prompt, cancel);
        let (text, _) = ran.map_err(|(e, _)| e)?;
        let result = reply_text(&text, now_ms());
        if matches!(
            result,
            Err(ReviewError::Limit { .. } | ReviewError::ReplyLimit { .. })
        ) {
            self.note_limit(pick, &text, record);
        }
        result
    }
}

impl Reviewer for RealReviewer {
    fn tool(&self) -> Option<String> {
        Reviewer::pick(self).map(|(tool, _)| tool)
    }

    fn pick(&self) -> Option<(String, String)> {
        let picks = self.picks_in_order(&Arc::new(AtomicBool::new(false)));
        open_or_first(self, picks).map(|(tool, model, _)| (tool, model))
    }

    fn ready(&self) -> bool {
        let said = self.asked_in_order(&Arc::new(AtomicBool::new(false)));
        said.can_start_later()
    }

    fn has_room(&self) -> bool {
        let said = self.asked_in_order(&Arc::new(AtomicBool::new(false)));
        !said.waits || !said.picks.is_empty()
    }

    fn refusals(&self) -> Option<String> {
        self.refusals_of(&self.picks_in_order(&Arc::new(AtomicBool::new(false))))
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
            self.keep_note(Some(t::bots::review_note_tool_none().to_string()));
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
        let Some(text) = review::prompt_in_part(
            &meta,
            &request.diff,
            request.rules.as_deref(),
            request.part.as_ref(),
        ) else {
            self.keep_note(Some(t::bots::review_note_prompt_unbuilt().to_string()));
            return Err(ReviewError::Failed);
        };
        let mut tried: Vec<String> = Vec::new();
        let mut failed: Vec<ReviewError> = Vec::new();
        let mut broke = false;
        for pick in &picks {
            if let Err(why) = self.allowed(pick) {
                tried.push(t::bots::review_note_tool_skipped(&pick.0, &pick.1, &why));
                continue;
            }
            let record = self.begin_hit(&pick.0);
            let result = match self.run_model(ROLE, pick, &text, cancel) {
                Ok((out, err)) => {
                    let parsed = interpret(&out, pick.1.clone(), now_ms());
                    if matches!(
                        parsed,
                        Err(ReviewError::Limit { .. } | ReviewError::ReplyLimit { .. })
                    ) {
                        self.note_limit(pick, &out, record);
                    }
                    broke |= matches!(parsed, Err(ReviewError::Failed));
                    parsed.map_err(|e| (e, failure_of_output(&out, &err)))
                }
                Err(failed) => Err(failed),
            };
            match result {
                Ok(done) => {
                    self.keep_note(fallback_note(&tried, Some(pick)));
                    return Ok(done);
                }
                Err((e, why)) if falls_back(&e) => {
                    tried.push(t::bots::review_note_tool_failed(&pick.0, &pick.1, &why));
                    failed.push(e);
                }
                Err((e, why)) => {
                    let note = fallback_note(&tried, None).unwrap_or_else(|| {
                        t::bots::review_note_tool_failed(&pick.0, &pick.1, &why)
                    });
                    self.keep_note(Some(note));
                    return Err(e);
                }
            }
        }
        self.keep_note(fallback_note(&tried, None));
        let skipped = tried.len() > failed.len();
        let now = now_ms();
        let error = match final_error(&failed) {
            ReviewError::Failed if skipped => ReviewError::Limit {
                resets_at: now + DEFAULT_WAIT_MS,
            },
            error => sooner_tool_first(error, now),
        };
        Err(match error {
            ReviewError::Limit { resets_at } if broke => ReviewError::ReplyLimit { resets_at },
            error => error,
        })
    }
}

pub fn sooner_tool_first(error: ReviewError, now: i64) -> ReviewError {
    let latest = now + DEFAULT_WAIT_MS;
    match error {
        ReviewError::Limit { resets_at } => ReviewError::Limit {
            resets_at: resets_at.min(latest),
        },
        ReviewError::ReplyLimit { resets_at } => ReviewError::ReplyLimit {
            resets_at: resets_at.min(latest),
        },
        other => other,
    }
}

fn resets_at_of_detected(hit: &quota::Detected, now: i64) -> i64 {
    let wait = hit
        .resets_in
        .filter(|secs| secs.is_finite() && *secs > 0.0)
        .map_or(DEFAULT_WAIT_MS, |secs| {
            ((secs * 1000.0) as i64).clamp(1_000, MAX_WAIT_MS)
        });
    now + wait
}

pub fn reply_limit(reply: &str) -> Option<quota::Detected> {
    let trimmed = reply.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_REPLY_LIMIT_BYTES
        || trimmed.contains(['\n', '\r', '{'])
    {
        return None;
    }
    let mut hit = quota::detect(trimmed)?;
    let max_secs = (DEFAULT_WAIT_MS / 1000) as f64;
    hit.resets_in = Some(
        hit.resets_in
            .filter(|secs| secs.is_finite() && *secs > 0.0)
            .map_or(max_secs, |secs| secs.min(max_secs)),
    );
    Some(hit)
}

fn error_limit(error: &str) -> Option<quota::Detected> {
    let mut hit = quota::detect(error)?;
    let max_secs = (MAX_WAIT_MS / 1000) as f64;
    hit.resets_in = hit
        .resets_in
        .filter(|secs| secs.is_finite() && *secs > 0.0)
        .map(|secs| secs.min(max_secs));
    Some(hit)
}

fn hit_of(text: &str) -> Option<quota::Detected> {
    let (reply, error) = reply_of(text)?;
    match error {
        Some(error) => error_limit(&error),
        None => reply_limit(&reply),
    }
}

pub fn reply_text(text: &str, now: i64) -> Result<String, ReviewError> {
    let Some((reply, error)) = reply_of(text) else {
        return Err(ReviewError::Failed);
    };
    if let Some(error) = error {
        return Err(match resets_at_of(&error, now) {
            Some(resets_at) => ReviewError::Limit { resets_at },
            None => match error_limit(&error) {
                Some(hit) => ReviewError::Limit {
                    resets_at: resets_at_of_detected(&hit, now),
                },
                None => ReviewError::Failed,
            },
        });
    }
    if let Some(hit) = reply_limit(&reply) {
        return Err(ReviewError::ReplyLimit {
            resets_at: resets_at_of_detected(&hit, now),
        });
    }
    Ok(reply)
}

pub fn interpret(text: &str, model: String, now: i64) -> Result<Reviewed, ReviewError> {
    let reply = reply_text(text, now)?;
    review::parse(&reply)
        .map(|findings| Reviewed { findings, model })
        .map_err(|_| ReviewError::Unparsable)
}

#[cfg(test)]
#[path = "review_real_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "review_fallback_tests.rs"]
mod fallback_tests;
