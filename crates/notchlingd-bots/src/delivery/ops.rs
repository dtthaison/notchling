use crate::op_group::OpGroup;
use notchling_local_api::{ops, ApiError, Caller, ErrorCode, OpSpec};
use notchling_work::delivery::check_names::{Origin, Unverifiable, Verdict};
use notchling_work::delivery::checkout_git::{Git, RealGit, StateCache};
use notchling_work::delivery::config::{self, parse_lenient, Config, Quarantine, State, FILE};
use notchling_work::delivery::date::iso_week;
use notchling_work::delivery::edit::{self, EditError};
use notchling_work::delivery::metrics::{compute, Input};
use notchling_work::delivery::model::MergedPull;
use notchling_work::delivery::source::{Source, MAX_PAGES};
use notchling_work::delivery::store::{self, ConfigNote, Snapshot};
use notchling_work::delivery::tier::{self, Rules};
use notchling_work::github::{Error, Repo};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const DEFAULT_DAYS: u32 = 30;
pub const MAX_DAYS: u32 = 90;
pub const ISSUE_CAP: usize = 150;
pub const DEFAULT_PULLS: u32 = 20;
pub const MAX_PULLS: u32 = 50;
pub const BUDGET: Duration = Duration::from_secs(90);
pub const HINT: &str = "Run notchling delivery metrics --project owner/repo.";
const DAY: u64 = 86_400;

pub type Projects = Arc<dyn Fn() -> Vec<(String, String)> + Send + Sync>;
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;
pub type ShadowErrors = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct DeliveryOps {
    source: Arc<dyn Source>,
    data_dir: PathBuf,
    projects: Projects,
    now: Clock,
    budget: Duration,
    git: Arc<dyn Git>,
    states: StateCache,
    branches: Mutex<Vec<(Repo, String)>>,
    bot_triggers: std::sync::OnceLock<bot_checks::BotTriggers>,
    shadow_errors: std::sync::OnceLock<ShadowErrors>,
}

pub(crate) struct Planned {
    pub repo: Repo,
    pub branch: String,
    pub state: State,
    pub hash: Option<String>,
    pub text: Option<String>,
    pub edit: edit::Edit,
}

pub(crate) struct QuarantineRead {
    pub repo: Repo,
    pub branch: String,
    pub path: String,
    pub text: Option<String>,
    pub limits: Quarantine,
}

struct Targets {
    repos: Vec<Repo>,
    named: bool,
}

fn system_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

pub(crate) fn no_project() -> ApiError {
    ApiError::bad_request("Say which project with --project owner/repo.").with_reason("no_project")
}

pub(crate) fn bad_value(message: String) -> ApiError {
    ApiError::bad_request(message).with_reason("bad_value")
}

fn days_of(args: &Value) -> Result<u32, ApiError> {
    let bad = || bad_value(format!("days is a whole number from 1 to {MAX_DAYS}"));
    match args.get("days") {
        None | Some(Value::Null) => Ok(DEFAULT_DAYS),
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=u64::from(MAX_DAYS)).contains(n))
            .map(|n| n as u32)
            .ok_or_else(bad),
    }
}

pub(crate) fn project_arg(args: &Value) -> Result<Option<String>, ApiError> {
    match args.get("project") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => {
            let text = text.trim();
            Ok((!text.is_empty()).then(|| text.to_string()))
        }
        Some(_) => Err(bad_value("project is text, like owner/repo".into())),
    }
}

fn count_of(args: &Value) -> Result<u32, ApiError> {
    let bad = || bad_value(format!("count is a whole number from 1 to {MAX_PULLS}"));
    match args.get("count") {
        None | Some(Value::Null) => Ok(DEFAULT_PULLS),
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=u64::from(MAX_PULLS)).contains(n))
            .map(|n| n as u32)
            .ok_or_else(bad),
    }
}

fn key_arg(args: &Value) -> Result<Option<String>, ApiError> {
    match args.get("key") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok((!text.is_empty()).then(|| text.clone())),
        Some(_) => Err(bad_value("key is text, like size.t0Lines".into())),
    }
}

fn edits_of(args: &Value, field: &str) -> Result<Vec<(String, String)>, ApiError> {
    let bad = || bad_value(format!("{field} is a list of {{key, value}}"));
    let items = match args.get(field) {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(items)) => items,
        Some(_) => return Err(bad()),
    };
    items
        .iter()
        .map(|item| {
            let key = item
                .get("key")
                .and_then(Value::as_str)
                .filter(|key| !key.is_empty())
                .ok_or_else(bad)?;
            let value = match item.get("value") {
                None => return Err(bad()),
                Some(Value::String(text)) => text.clone(),
                Some(other) => serde_json::to_string(other).map_err(|_| bad())?,
            };
            Ok((key.to_string(), value))
        })
        .collect()
}

fn out_of_time() -> ApiError {
    ApiError::new(
        ErrorCode::Failed,
        "Stopped before this project: the time limit was reached.",
    )
    .with_reason("out_of_time")
}

fn github_error(error: &Error) -> ApiError {
    let (reason, message) = match error {
        Error::NotFound => (
            "not_found",
            "GitHub has no such repository, or this Mac can't see it.".to_string(),
        ),
        Error::Forbidden => (
            "forbidden",
            "GitHub refused access. Check that gh is signed in with access to the repository."
                .to_string(),
        ),
        Error::RateLimited(_) => (
            "rate_limited",
            "GitHub is limiting requests. Try again later.".to_string(),
        ),
        Error::Timeout | Error::Unavailable(_) | Error::Server(_) => (
            "github_unavailable",
            "GitHub can't be reached right now. Check that gh is installed and signed in."
                .to_string(),
        ),
        Error::Refused(why) => ("switch_off", (*why).to_string()),
        Error::Invalid(_) | Error::Status(_) | Error::Unreadable(_) => (
            "github_error",
            format!("GitHub gave an answer Notchling can't use: {error}."),
        ),
    };
    ApiError::new(ErrorCode::Failed, message).with_reason(reason)
}

fn edit_error(error: &EditError) -> ApiError {
    let reason = match error {
        EditError::NoSuchKey(_) => "no_such_key",
        EditError::ReadOnly(_) => "read_only",
        EditError::BadValue(_) => "bad_value",
        EditError::Unreadable(_) => "unreadable",
        EditError::Invalid(_) => "invalid",
    };
    ApiError::bad_request(error.to_string()).with_reason(reason)
}

fn reason_of(error: &ApiError) -> String {
    error
        .data
        .as_ref()
        .and_then(|data| data.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or(error.code.as_str())
        .to_string()
}

fn state_name(state: State) -> &'static str {
    match state {
        State::Missing => "missing",
        State::Valid => "valid",
        State::Broken => "broken",
    }
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}

fn summary(snapshot: &Snapshot) -> Value {
    json!({
        "at": snapshot.at,
        "week": snapshot.week,
        "days": snapshot.days,
        "merged": snapshot.metrics.merged,
        "mainRed": snapshot.metrics.main_red.count,
        "flakeRate": snapshot.metrics.flake.rate,
        "cancelled": snapshot.metrics.main_cancelled,
        "followUpRate": snapshot.metrics.follow_ups.rate,
    })
}

fn trend(last: &Snapshot, previous: &Snapshot) -> Value {
    if last.days != previous.days {
        return Value::Null;
    }
    let flake = match (last.metrics.flake.rate, previous.metrics.flake.rate) {
        (Some(now), Some(before)) => Some(round4(now - before)),
        _ => None,
    };
    json!({
        "merged": i64::from(last.metrics.merged) - i64::from(previous.metrics.merged),
        "mainRed": i64::from(last.metrics.main_red.count)
            - i64::from(previous.metrics.main_red.count),
        "flakeRate": flake,
    })
}

fn notes(
    pulls_cut: bool,
    runs_cut: bool,
    unread: usize,
    state: State,
    problem: Option<String>,
) -> Vec<String> {
    let mut notes = Vec::new();
    if pulls_cut {
        notes.push(format!(
            "the pull request list was cut at {MAX_PAGES} pages"
        ));
    }
    if runs_cut {
        notes.push("the run list was cut".to_string());
    }
    match unread {
        0 => {}
        1 => notes.push("1 issue was not read".to_string()),
        n => notes.push(format!("{n} issues were not read")),
    }
    match (state, problem) {
        (State::Broken, Some(problem)) => {
            notes.push(format!("the config file is broken: {problem}"));
        }
        (State::Broken, None) => notes.push("the config file is broken".to_string()),
        (State::Missing, _) => notes.push(format!("no {FILE}: defaults used")),
        (State::Valid, _) => {}
    }
    notes
}

fn closing_issues(pulls: &[MergedPull]) -> Vec<u64> {
    let mut ordered: Vec<&MergedPull> = pulls.iter().collect();
    ordered.sort_by_key(|p| std::cmp::Reverse((p.merged, p.number)));
    let mut seen = BTreeSet::new();
    let mut numbers = Vec::new();
    for pull in ordered {
        for number in &pull.closes {
            if seen.insert(*number) {
                numbers.push(*number);
            }
        }
    }
    numbers
}

impl DeliveryOps {
    pub fn build(source: Arc<dyn Source>, data_dir: PathBuf, projects: Projects) -> DeliveryOps {
        DeliveryOps {
            source,
            data_dir,
            projects,
            now: Arc::new(system_now),
            budget: BUDGET,
            git: Arc::new(RealGit::default()),
            states: StateCache::new(),
            branches: Mutex::new(Vec::new()),
            bot_triggers: std::sync::OnceLock::new(),
            shadow_errors: std::sync::OnceLock::new(),
        }
    }

    pub fn bind_shadow_errors(&self, errors: ShadowErrors) {
        let _ = self.shadow_errors.set(errors);
    }

    pub fn bind_bot_triggers(&self, triggers: bot_checks::BotTriggers) {
        let _ = self.bot_triggers.set(triggers);
    }

    pub fn with_git(mut self, git: Arc<dyn Git>) -> DeliveryOps {
        self.git = git;
        self
    }

    fn remember_branch(&self, repo: &Repo, branch: &str) {
        let mut known = self.branches.lock().unwrap_or_else(|e| e.into_inner());
        known.retain(|(was, _)| was != repo);
        known.push((repo.clone(), branch.to_string()));
    }

    pub(crate) fn check_branch(&self, repo: &Repo, config: &Config) -> String {
        let known = self.branches.lock().unwrap_or_else(|e| e.into_inner());
        known
            .iter()
            .find(|(was, _)| was == repo)
            .map_or_else(|| config.branch.clone(), |(_, branch)| branch.clone())
    }

    pub fn new(source: Arc<dyn Source>, data_dir: PathBuf, projects: Projects) -> Arc<DeliveryOps> {
        Arc::new(DeliveryOps::build(source, data_dir, projects))
    }

    pub fn with_clock(mut self, now: Clock) -> DeliveryOps {
        self.now = now;
        self
    }

    pub fn with_budget(mut self, budget: Duration) -> DeliveryOps {
        self.budget = budget;
        self
    }

    fn resolve(&self, name: &str) -> Result<Repo, ApiError> {
        if let Ok(repo) = Repo::parse(name) {
            return Ok(repo);
        }
        (self.projects)()
            .into_iter()
            .find(|(project, _)| project == name)
            .and_then(|(_, repo)| Repo::parse(&repo).ok())
            .ok_or_else(|| {
                ApiError::bad_request(format!(
                    "{name} is not a project Notchling knows. Use owner/repo."
                ))
                .with_reason("no_project")
            })
    }

    fn one(&self, args: &Value) -> Result<Repo, ApiError> {
        match project_arg(args)? {
            Some(name) => self.resolve(&name),
            None => Err(no_project()),
        }
    }

    fn targets(&self, args: &Value) -> Result<Targets, ApiError> {
        if let Some(name) = project_arg(args)? {
            return Ok(Targets {
                repos: vec![self.resolve(&name)?],
                named: true,
            });
        }
        let mut repos: Vec<Repo> = Vec::new();
        for (_, text) in (self.projects)() {
            if let Ok(repo) = Repo::parse(&text) {
                if !repos.contains(&repo) {
                    repos.push(repo);
                }
            }
        }
        Ok(Targets {
            repos,
            named: false,
        })
    }

    pub(crate) fn read_config(&self, repo: &Repo) -> Result<(String, Option<String>), ApiError> {
        let branch = self
            .source
            .default_branch(repo)
            .map_err(|e| github_error(&e))?;
        self.remember_branch(repo, &branch);
        let text = self
            .source
            .config_text(repo, &branch)
            .map_err(|e| github_error(&e))?;
        Ok((branch, text))
    }

    pub(crate) fn quarantine_read(&self, args: &Value) -> Result<QuarantineRead, ApiError> {
        let repo = self.one(args)?;
        let (branch, config_text) = self.read_config(&repo)?;
        let limits = config::load(config_text.as_deref()).config.quarantine;
        let text = self
            .source
            .file_text(&repo, &branch, &limits.file)
            .map_err(|e| github_error(&e))?;
        Ok(QuarantineRead {
            repo,
            branch,
            path: limits.file.clone(),
            text,
            limits,
        })
    }

    pub(crate) fn now(&self) -> u64 {
        (self.now)()
    }

    fn issues(
        &self,
        repo: &Repo,
        pulls: &[MergedPull],
        started: Instant,
    ) -> (BTreeMap<u64, u64>, usize) {
        let numbers = closing_issues(pulls);
        let wanted = numbers.len().min(ISSUE_CAP);
        let mut unread = numbers.len() - wanted;
        let mut found = BTreeMap::new();
        for (i, number) in numbers.iter().take(wanted).enumerate() {
            if started.elapsed() >= self.budget {
                unread += wanted - i;
                break;
            }
            match self.source.issue_created(repo, *number) {
                Ok(Some(created)) => {
                    found.insert(*number, created);
                }
                Ok(None) => {}
                Err(
                    Error::RateLimited(_)
                    | Error::Forbidden
                    | Error::Timeout
                    | Error::Unavailable(_),
                ) => {
                    unread += wanted - i;
                    break;
                }
                Err(_) => unread += 1,
            }
        }
        (found, unread)
    }

    fn measure(
        &self,
        repo: &Repo,
        days: u32,
        now: u64,
        started: Instant,
    ) -> Result<Value, ApiError> {
        let (default, text) = self.read_config(repo)?;
        let loaded = config::load(text.as_deref());
        let branch = if loaded.state == State::Valid {
            loaded.config.branch.clone()
        } else {
            default
        };
        let since = now.saturating_sub(u64::from(days) * DAY);
        let pulls = self
            .source
            .merged_pulls(repo, &branch, since)
            .map_err(|e| github_error(&e))?;
        let runs = self
            .source
            .runs(repo, since)
            .map_err(|e| github_error(&e))?;
        let (issues, unread) = self.issues(repo, &pulls.value, started);
        let metrics = compute(&Input {
            now,
            days,
            branch: &branch,
            pulls: &pulls.value,
            runs: &runs.value,
            issues: &issues,
        });
        let problem = loaded.problem.as_ref().map(ToString::to_string);
        let snapshot = Snapshot {
            project: repo.full(),
            week: iso_week(now),
            days,
            at: now,
            branch,
            config: ConfigNote {
                state: state_name(loaded.state).to_string(),
                hash: loaded.hash.clone(),
                problem: problem.clone(),
            },
            complete: !pulls.truncated && !runs.truncated && unread == 0,
            metrics,
        };
        store::record(&self.data_dir, snapshot.clone())
            .map_err(|e| ApiError::internal(format!("the snapshot was not kept: {e}")))?;
        let mut value = serde_json::to_value(&snapshot)
            .map_err(|e| ApiError::internal(format!("snapshot: {e}")))?;
        let notes = notes(
            pulls.truncated,
            runs.truncated,
            unread,
            loaded.state,
            problem,
        );
        if let Some(map) = value.as_object_mut() {
            map.insert("notes".into(), json!(notes));
        }
        Ok(value)
    }

    pub fn metrics(&self, args: &Value) -> Result<Value, ApiError> {
        let days = days_of(args)?;
        let targets = self.targets(args)?;
        if targets.repos.is_empty() {
            return Err(no_project());
        }
        let now = (self.now)();
        let mut done = Vec::new();
        let mut errors: Vec<(String, ApiError)> = Vec::new();
        let started = Instant::now();
        for repo in &targets.repos {
            if started.elapsed() >= self.budget && (!done.is_empty() || !errors.is_empty()) {
                errors.push((repo.full(), out_of_time()));
                continue;
            }
            match self.measure(repo, days, now, started) {
                Ok(value) => done.push(value),
                Err(error) if targets.named => return Err(error),
                Err(error) => errors.push((repo.full(), error)),
            }
        }
        if done.is_empty() {
            if let Some((_, first)) = errors.into_iter().next() {
                return Err(first);
            }
            return Err(no_project());
        }
        let errors: Vec<Value> = errors
            .iter()
            .map(|(project, error)| {
                json!({
                    "project": project,
                    "reason": reason_of(error),
                    "message": error.message,
                })
            })
            .collect();
        Ok(json!({"projects": done, "errors": errors}))
    }

    fn shadow_error(&self, project: &str) -> Option<String> {
        self.shadow_errors.get().and_then(|of| of(project))
    }

    pub fn status(&self, args: &Value) -> Result<Value, ApiError> {
        let kept =
            |e: String| ApiError::internal(format!("the delivery numbers can't be read: {e}"));
        let names = match project_arg(args)? {
            Some(name) => vec![self.resolve(&name)?.full()],
            None => {
                let mut names = store::projects(&self.data_dir).map_err(kept)?;
                for repo in self.targets(args)?.repos {
                    let name = repo.full();
                    if self.shadow_error(&name).is_some()
                        && !names.iter().any(|n| n.eq_ignore_ascii_case(&name))
                    {
                        names.push(name);
                    }
                }
                names
            }
        };
        let mut rows = Vec::new();
        let mut any = false;
        for name in names {
            let list = store::snapshots(&self.data_dir, Some(&name)).map_err(kept)?;
            let last = list.last();
            let previous = list.len().checked_sub(2).and_then(|i| list.get(i));
            any |= last.is_some();
            let last_value = match last {
                Some(snapshot) => serde_json::to_value(snapshot)
                    .map_err(|e| ApiError::internal(format!("snapshot: {e}")))?,
                None => Value::Null,
            };
            let trend_value = match (last, previous) {
                (Some(last), Some(previous)) => trend(last, previous),
                _ => Value::Null,
            };
            let (sources, unknown) = match Repo::parse(&name) {
                Ok(repo) => {
                    let (folder, resolved) = crate::delivery_checks::local(&self.data_dir, &repo);
                    let config = folder
                        .as_deref()
                        .map(|folder| crate::delivery_checks::local_config(Path::new(folder)));
                    let waiting = config.as_ref().and_then(Option::as_ref).and_then(|config| {
                        bot_checks::untriggered(self.bot_triggers.get(), &repo, config)
                    });
                    let autonomy_view = config.as_ref().and_then(Option::as_ref).map(|config| {
                        evidence_view::autonomy(config, &crate::autonomy_ops::conditions_now())
                    });
                    let (verdict, remote_at) = match config {
                        Some(None) => (Verdict::Unverifiable(Unverifiable::ConfigUnreadable), None),
                        Some(Some(config)) => {
                            let branch = self.check_branch(&repo, &config);
                            let now = (self.now)();
                            let look = |root: &Path| {
                                self.states.look(self.git.as_ref(), root, &branch, now)
                            };
                            crate::delivery_checks::verdict(
                                &look,
                                folder.as_deref(),
                                &config,
                                &resolved,
                                &branch,
                            )
                        }
                        None => (Verdict::Unverifiable(Unverifiable::NoCheckout), None),
                    };
                    let mut values = crate::delivery_checks::verdict_values(&verdict);
                    if let Some(at) = remote_at {
                        values.push(("remoteRefAt", json!(at)));
                    }
                    if let Some(waiting) = waiting {
                        values.push(("botChecksWaiting", waiting));
                    }
                    if let Some(view) = autonomy_view {
                        values.push(("autonomy", view));
                    }
                    (crate::delivery_checks::status_value(&resolved), values)
                }
                Err(_) => (Value::Null, Vec::new()),
            };
            let mut row = json!({
                "project": name,
                "last": last_value,
                "previous": previous.map(summary),
                "trend": trend_value,
                "sources": sources,
            });
            for (key, value) in unknown {
                row[key] = value;
            }
            if let Some(error) = self.shadow_error(&name) {
                row["shadowError"] = json!(error);
            }
            rows.push(row);
        }
        let mut reply = json!({"projects": rows});
        if !any {
            if let Some(map) = reply.as_object_mut() {
                map.insert("hint".into(), json!(HINT));
            }
        }
        Ok(reply)
    }

    pub fn config_get(&self, args: &Value) -> Result<Value, ApiError> {
        let repo = self.one(args)?;
        let key = key_arg(args)?;
        let edits = edits_of(args, "set")?;
        let wants_edit = args.get("set").is_some_and(|v| !v.is_null());
        let (branch, text) = self.read_config(&repo)?;
        let loaded = config::load(text.as_deref());
        let readable: Config = match &text {
            Some(text) => parse_lenient(text).unwrap_or_else(|_| loaded.config.clone()),
            None => loaded.config.clone(),
        };
        let whole = edit::get(&readable, "").map_err(|e| edit_error(&e))?;
        let mut reply = json!({
            "project": repo.full(),
            "branch": branch,
            "path": FILE,
            "state": loaded.state,
            "problem": loaded.problem.as_ref().map(ToString::to_string),
            "hash": loaded.hash,
            "unknown": readable.unknown_keys(),
            "config": whole,
        });
        let Some(map) = reply.as_object_mut() else {
            return Err(ApiError::internal("reply is not an object"));
        };
        if let Some(key) = key {
            let value = edit::get(&readable, &key).map_err(|e| edit_error(&e))?;
            map.insert("value".into(), value);
        }
        if wants_edit {
            let pairs: Vec<(&str, &str)> = edits
                .iter()
                .map(|(key, value)| (key.as_str(), value.as_str()))
                .collect();
            let edit = edit::apply(text.as_deref(), &pairs).map_err(|e| edit_error(&e))?;
            let value = serde_json::to_value(&edit)
                .map_err(|e| ApiError::internal(format!("edit: {e}")))?;
            map.insert("edit".into(), value);
        }
        Ok(reply)
    }

    pub(crate) fn planned(&self, args: &Value) -> Result<Planned, ApiError> {
        let repo = self.one(args)?;
        let edits = edits_of(args, "changes")?;
        if edits.is_empty() {
            return Err(bad_value(
                "changes needs at least one {key, value}".to_string(),
            ));
        }
        let (branch, text) = self.read_config(&repo)?;
        let loaded = config::load(text.as_deref());
        let pairs: Vec<(&str, &str)> = edits
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        let edit = edit::apply(text.as_deref(), &pairs).map_err(|e| edit_error(&e))?;
        Ok(Planned {
            repo,
            branch,
            state: loaded.state,
            hash: loaded.hash,
            text,
            edit,
        })
    }

    pub(crate) fn project_name(&self, repo: &Repo) -> Option<String> {
        (self.projects)()
            .into_iter()
            .find(|(_, text)| Repo::parse(text).is_ok_and(|known| &known == repo))
            .map(|(name, _)| name)
    }

    pub(crate) fn phase_guard(&self, plan: &Planned) -> Result<(), ApiError> {
        let Ok(next) = parse_lenient(&plan.edit.content) else {
            return Ok(());
        };
        if next.phase == 0 {
            return Ok(());
        }
        let (folder, resolved) = crate::delivery_checks::local(&self.data_dir, &plan.repo);
        let branch = self.check_branch(&plan.repo, &next);
        let look = crate::delivery_checks::fresh_look(self.git.as_ref(), &branch);
        let (verdict, _) =
            crate::delivery_checks::verdict(&look, folder.as_deref(), &next, &resolved, &branch);
        let found = match verdict {
            Verdict::Checked(found) => found,
            Verdict::Unverifiable(why) => {
                let why = serde_json::to_value(&why).unwrap_or(Value::Null);
                let text = crate::delivery_text_sources::unverifiable_text(&why);
                let message = notchling_locale::delivery::unverifiable_refused(&text);
                return Err(ApiError::bad_request(message).with_reason("unverifiable"));
            }
        };
        let mut message = Vec::new();
        for origin in [Origin::Delivery, Origin::Checks] {
            let mut names: Vec<&str> = Vec::new();
            for item in found.unknown.iter().filter(|item| item.from == origin) {
                if !names.contains(&item.name.as_str()) {
                    names.push(&item.name);
                }
            }
            if names.is_empty() {
                continue;
            }
            let names = names.join(", ");
            message.push(match origin {
                Origin::Delivery => notchling_locale::delivery::unknown_checks_refused(&names),
                Origin::Checks => notchling_locale::delivery::unknown_checks_refused_checks(&names),
            });
        }
        let reason = if message.is_empty() {
            "unverifiable"
        } else {
            "unknown_checks"
        };
        let mut causes: Vec<String> = Vec::new();
        for item in &found.unsure {
            let why = serde_json::to_value(&item.why).unwrap_or(Value::Null);
            let text = crate::delivery_text_sources::unverifiable_text(&why);
            if !causes.contains(&text) {
                causes.push(text);
            }
        }
        if !causes.is_empty() {
            message.push(notchling_locale::delivery::unverifiable_refused(
                &causes.join(" "),
            ));
        }
        if message.is_empty() {
            return Ok(());
        }
        Err(ApiError::bad_request(message.join(" ")).with_reason(reason))
    }

    pub fn config_set(&self, args: &Value) -> Result<Value, ApiError> {
        let plan = self.planned(args)?;
        self.phase_guard(&plan)?;
        Ok(json!({
            "project": plan.repo.full(),
            "branch": plan.branch,
            "path": plan.edit.path,
            "content": plan.edit.content,
            "changes": plan.edit.changes,
            "unknown": plan.edit.unknown,
            "base": {"state": plan.state, "hash": plan.hash},
        }))
    }
}

impl DeliveryOps {
    pub fn config_preview(&self, args: &Value) -> Result<Value, ApiError> {
        let count = count_of(args)?;
        let plan = self.planned(args)?;
        let fetched = self
            .source
            .recent_changes(&plan.repo, &plan.branch, count as usize)
            .map_err(|e| github_error(&e))?;
        let before = Rules::from_text(plan.text.as_deref());
        let after = Rules::from_text(Some(&plan.edit.content));
        let found = tier::preview(&before, &after, &fetched.value);
        let cut = fetched.value.iter().any(|pull| pull.files_cut);
        let mut reply = serde_json::to_value(&found)
            .map_err(|e| ApiError::internal(format!("preview: {e}")))?;
        let Some(map) = reply.as_object_mut() else {
            return Err(ApiError::internal("reply is not an object"));
        };
        map.insert("project".into(), json!(plan.repo.full()));
        map.insert("branch".into(), json!(plan.branch));
        map.insert("complete".into(), json!(!fetched.truncated && !cut));
        map.insert("judged".into(), json!("paths, sizes and commits"));
        Ok(reply)
    }
}

impl OpGroup for DeliveryOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::DELIVERY_METRICS
            | ops::DELIVERY_STATUS
            | ops::DELIVERY_CONFIG_GET
            | ops::DELIVERY_CONFIG_PREVIEW => Some(OpSpec::AGENT_READ),
            ops::DELIVERY_CONFIG_SET => Some(OpSpec::APP),
            _ => None,
        }
    }

    fn call(&self, _caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        match op {
            ops::DELIVERY_METRICS => self.metrics(args),
            ops::DELIVERY_STATUS => self.status(args),
            ops::DELIVERY_CONFIG_GET => self.config_get(args),
            ops::DELIVERY_CONFIG_SET => self.config_set(args),
            ops::DELIVERY_CONFIG_PREVIEW => self.config_preview(args),
            other => Err(ApiError::internal(format!("{other} has no handler"))),
        }
    }
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod delivery_ops_tests;

#[cfg(test)]
#[path = "preview_tests.rs"]
mod delivery_preview_tests;

#[cfg(test)]
#[path = "names_tests.rs"]
mod delivery_names_tests;

#[path = "bot_checks.rs"]
pub mod bot_checks;

#[path = "evidence.rs"]
pub mod evidence_view;

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod delivery_evidence_tests;
