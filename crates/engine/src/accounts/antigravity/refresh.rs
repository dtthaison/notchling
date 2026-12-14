use super::*;
use crate::accounts::antigravity::cli_usage::{self, Form, RefreshError};
use crate::accounts::antigravity::isolation;
#[cfg(unix)]
use crate::accounts::antigravity::refresh_run::SystemAgy;
use crate::accounts::antigravity::scoped_home::{self, ScopedHome};
use crate::providers::{RefreshDone, RefreshFailure};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const COOLDOWN: f64 = 60.0;
pub const RUN_LIMIT: Duration = Duration::from_secs(90);
pub const VERSION_LIMIT: Duration = Duration::from_secs(10);
const PS_ARGS: [&str; 2] = ["-axo", "pid=,etime=,command="];
const WAIT_FOR_LOCK: Duration = Duration::from_millis(20);

pub struct AgyJob {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub limit: Duration,
}

#[derive(Default)]
pub struct AgyOutput {
    pub exit: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
    pub cancelled: bool,
    pub over_cap: bool,
    pub not_started: bool,
}

impl AgyOutput {
    pub fn with_failed_start(mut self) -> AgyOutput {
        self.not_started = true;
        self
    }
}

pub trait AgyRunner: Send + Sync {
    fn run(&self, job: &AgyJob, cancel: &AtomicBool) -> AgyOutput;
}

#[cfg(not(unix))]
struct SystemAgy;

#[cfg(not(unix))]
impl AgyRunner for SystemAgy {
    fn run(&self, _job: &AgyJob, _cancel: &AtomicBool) -> AgyOutput {
        AgyOutput::default().with_failed_start()
    }
}

pub type EnvLookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub(super) struct Refreshing {
    pub cancel: Arc<AtomicBool>,
}

pub(super) struct RefreshParts {
    pub runner: Arc<dyn AgyRunner>,
    pub env: EnvLookup,
    pub budget: Duration,
}

impl RefreshParts {
    pub(super) fn system() -> RefreshParts {
        RefreshParts {
            runner: Arc::new(SystemAgy),
            env: Arc::new(|name| std::env::var(name).ok()),
            budget: RUN_LIMIT,
        }
    }
}

#[derive(Default)]
pub(super) struct Trace {
    version: Option<String>,
    form: Option<&'static str>,
    exit: Option<i32>,
    millis: u64,
    files: Vec<&'static str>,
    access_changed: bool,
    expiry_changed: bool,
    refresh_changed: bool,
    identity_ok: bool,
    live_unchanged: bool,
    turns: Option<f64>,
    tokens: Option<f64>,
    conversation_empty: Option<bool>,
    rotation_saved: bool,
    left_behind: bool,
    cleanup_retried: bool,
    isolation: Option<&'static str>,
    error: Option<&'static str>,
    detail: Option<String>,
}

impl Trace {
    pub(super) fn rotation_lost(&self) -> bool {
        self.refresh_changed && !self.rotation_saved
    }

    pub(super) fn to_json(&self) -> Value {
        json!({
            "agy_version": self.version,
            "form": self.form,
            "exit": self.exit,
            "millis": self.millis,
            "token_files": self.files,
            "access_token_changed": self.access_changed,
            "expiry_changed": self.expiry_changed,
            "refresh_token_changed": self.refresh_changed,
            "identity_ok": self.identity_ok,
            "live_unchanged": self.live_unchanged,
            "turns": self.turns,
            "tokens": self.tokens,
            "conversation_empty": self.conversation_empty,
            "rotation_saved": self.rotation_saved,
            "left_behind": self.left_behind,
            "cleanup_retried": self.cleanup_retried,
            "isolation": self.isolation,
            "error": self.error,
            "detail": self.detail,
        })
    }
}

struct Failed {
    error: RefreshError,
    trace: Trace,
}

impl From<RefreshError> for Box<Failed> {
    fn from(error: RefreshError) -> Box<Failed> {
        Box::new(Failed {
            error,
            trace: Trace::default(),
        })
    }
}

struct Prepared {
    program: PathBuf,
    saved: String,
    live_before: Option<String>,
    home: ScopedHome,
    cancel: Arc<AtomicBool>,
    deadline: Instant,
}

fn token_value(login: &str, key: &str) -> Option<Value> {
    serde_json::from_str::<Value>(login)
        .ok()?
        .pointer(&format!("/token/{key}"))
        .cloned()
}

pub(super) fn refresh_token_of(login: &str) -> Option<String> {
    token_value(login, "refresh_token")?
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

fn parse_etime(text: &str) -> Option<f64> {
    let (days, rest) = match text.split_once('-') {
        Some((d, r)) => (d.parse::<f64>().ok()?, r),
        None => (0.0, text),
    };
    let mut seconds = 0.0;
    for part in rest.split(':') {
        seconds = seconds * 60.0 + part.parse::<f64>().ok()?;
    }
    Some(days * 86_400.0 + seconds)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LiveServer {
    pub pid: u32,
    pub started: f64,
    pub wants_token: bool,
}

fn split_ps_line(line: &str) -> Option<(u32, &str, &str)> {
    let line = line.trim_start();
    let end_pid = line.find(char::is_whitespace)?;
    let pid = line[..end_pid].parse().ok()?;
    let rest = line[end_pid..].trim_start();
    let end_etime = rest.find(char::is_whitespace)?;
    let etime = &rest[..end_etime];
    let command = rest[end_etime..].trim_start();
    (!command.is_empty()).then_some((pid, etime, command))
}

fn server_wants_token(command: &str) -> Option<bool> {
    let first = command.split_whitespace().next()?;
    if first.rsplit('/').next() == Some("agy") {
        return Some(false);
    }
    let exe = command.split(" --").next().unwrap_or("").trim();
    let name = exe.rsplit('/').next()?;
    (name == "language_server" || name.starts_with("language_server_macos")).then_some(true)
}

pub(super) fn live_servers(ps: &str, now: f64) -> Vec<LiveServer> {
    ps.lines()
        .filter_map(|line| {
            let (pid, etime, command) = split_ps_line(line)?;
            let wants_token = server_wants_token(command)?;
            let started = now - parse_etime(etime)?;
            Some(LiveServer {
                pid,
                started,
                wants_token,
            })
        })
        .collect()
}

#[cfg(test)]
pub(super) fn agy_started(ps: &str, now: f64) -> Vec<f64> {
    live_servers(ps, now)
        .into_iter()
        .filter(|s| !s.wants_token)
        .map(|s| s.started)
        .collect()
}

fn tripwire_numbers(root: &Value, trace: &mut Trace) {
    trace.turns = root.get("num_turns").and_then(Value::as_f64);
    trace.tokens = root.pointer("/usage/total_tokens").and_then(Value::as_f64);
    trace.conversation_empty = root
        .get("conversation_id")
        .and_then(Value::as_str)
        .map(str::is_empty);
}

impl Inner {
    pub(super) fn set_active(&mut self, next: Option<String>, now: f64) {
        if self.active == next {
            return;
        }
        if let Some(previous) = self.active.take() {
            self.left_at.insert(previous, now);
        }
        self.active = next;
    }
}

impl AntigravityStore {
    pub fn with_refresh(mut self, runner: Arc<dyn AgyRunner>, env: EnvLookup) -> AntigravityStore {
        self.set_refresh(runner, env);
        self
    }

    pub fn set_refresh(&mut self, runner: Arc<dyn AgyRunner>, env: EnvLookup) {
        self.refresh = RefreshParts {
            runner,
            env,
            budget: RUN_LIMIT,
        };
    }

    pub(super) fn cancel_refresh(&self) {
        if let Some(r) = lock(&self.inner).refreshing.as_ref() {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }

    pub(super) fn stop_refresh_and_wait(&self) {
        self.cancel_refresh();
        drop(lock(&self.gate));
    }

    fn refusal(&self, id: &str, now: f64) -> Result<(), RefreshError> {
        self.refusal_with(id, now, true)
    }

    pub(super) fn refusal_with(
        &self,
        id: &str,
        now: f64,
        cooldown: bool,
    ) -> Result<(), RefreshError> {
        if cfg!(not(unix)) {
            return Err(RefreshError::UnsupportedOs);
        }
        if let Some(off) = lock(&self.inner).refresh_off {
            return Err(off);
        }
        self.capture_checked().map_err(|_| RefreshError::Failed)?;
        let inner = lock(&self.inner);
        let Some(target) = inner.accounts.iter().find(|a| a.id == id) else {
            return Err(RefreshError::NoAccount);
        };
        if inner.active.as_deref() == Some(id) {
            return Err(RefreshError::Active);
        }
        let same_email = inner
            .active
            .as_ref()
            .and_then(|active| inner.accounts.iter().find(|a| &a.id == active))
            .is_some_and(|a| a.email.eq_ignore_ascii_case(&target.email));
        if same_email || inner.busy || inner.adding || inner.delegated.contains_key(id) {
            return Err(if same_email {
                RefreshError::InUse
            } else {
                RefreshError::Busy
            });
        }
        if cooldown
            && inner
                .last_refresh
                .get(id)
                .is_some_and(|at| now - at < COOLDOWN)
        {
            return Err(RefreshError::Cooldown);
        }
        let email = target.email.clone();
        let left = inner.left_at.get(id).copied();
        drop(inner);
        let Some(ps) = self
            .deps
            .procs
            .capture("/bin/ps", &PS_ARGS, Duration::from_secs(10))
        else {
            return Err(RefreshError::InUse);
        };
        let app_running = self.is_running();
        let suspects: Vec<(u32, bool)> = live_servers(&ps, now)
            .into_iter()
            .filter(|s| {
                s.wants_token
                    || match left {
                        None => true,
                        Some(at) => s.started < at + 2.0,
                    }
            })
            .map(|s| (s.pid, s.wants_token))
            .collect();
        let in_use = app_running || !suspects.is_empty();
        let agy_in_use = suspects.iter().any(|(_, wants_token)| !wants_token);
        if in_use
            && ((cooldown && agy_in_use)
                || !quota::other_logins(
                    self.deps.procs.as_ref(),
                    self.deps.http.as_ref(),
                    &self.paths.hub_dir,
                    &email,
                    app_running,
                    &suspects,
                ))
        {
            return Err(RefreshError::InUse);
        }
        if self.deps.procs.find_binary("agy").is_none() {
            return Err(RefreshError::NoAgy);
        }
        Ok(())
    }

    pub fn refresh_refusal(&self, id: &str) -> Result<(), RefreshError> {
        let Ok(_op) = self.op.try_lock() else {
            return Err(RefreshError::Busy);
        };
        if self.gate.try_lock().is_err() {
            return Err(RefreshError::Busy);
        }
        self.refusal(id, (self.deps.clock)())
    }

    fn prepare(&self, id: &str, started: Instant) -> Result<Prepared, RefreshError> {
        let _op = self.op.try_lock().map_err(|_| RefreshError::Busy)?;
        let now = (self.deps.clock)();
        self.refusal(id, now)?;
        let program = self
            .deps
            .procs
            .find_binary("agy")
            .ok_or(RefreshError::NoAgy)?;
        let saved = match self.saved_copy(id) {
            Ok(Some(saved)) => saved,
            Ok(None) => return Err(RefreshError::SignIn),
            Err(_) => return Err(RefreshError::Failed),
        };
        if login::account_in(&saved).map(|a| a.id).as_deref() != Some(id) {
            return Err(RefreshError::WrongAccount);
        }
        let live_before = self
            .read_login_checked()
            .map_err(|_| RefreshError::Failed)?;
        let home = ScopedHome::create(&self.paths.data_dir).map_err(|_| RefreshError::Failed)?;
        home.stage(&saved).map_err(|_| RefreshError::Failed)?;
        let cancel = Arc::new(AtomicBool::new(false));
        let mut inner = lock(&self.inner);
        inner.refreshing = Some(Refreshing {
            cancel: cancel.clone(),
        });
        inner.last_refresh.insert(id.to_string(), now);
        drop(inner);
        Ok(Prepared {
            program,
            saved,
            live_before,
            home,
            cancel,
            deadline: started + self.refresh.budget,
        })
    }

    fn job_in(
        &self,
        home: &ScopedHome,
        prepared: &Prepared,
        args: Vec<String>,
        limit: Duration,
    ) -> Result<AgyJob, RefreshError> {
        let left = prepared.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(RefreshError::Timeout);
        }
        Ok(AgyJob {
            program: prepared.program.clone(),
            args,
            env: home.env(self.refresh.env.as_ref()),
            cwd: home.work(),
            limit: limit.min(left),
        })
    }

    fn job(
        &self,
        prepared: &Prepared,
        args: Vec<String>,
        limit: Duration,
    ) -> Result<AgyJob, RefreshError> {
        self.job_in(&prepared.home, prepared, args, limit)
    }

    fn version_form(&self, prepared: &Prepared, trace: &mut Trace) -> Result<Form, RefreshError> {
        let out = self.refresh.runner.run(
            &self.job(prepared, vec!["--version".to_string()], VERSION_LIMIT)?,
            &prepared.cancel,
        );
        interrupted(&out)?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        let version = cli_usage::parse_version(&text).ok_or(RefreshError::BadOutput)?;
        trace.version = Some(format!("{}.{}.{}", version.0, version.1, version.2));
        cli_usage::form_for(version)
    }

    fn isolation_check(
        &self,
        prepared: &Prepared,
        form: Form,
        trace: &mut Trace,
    ) -> Result<(), RefreshError> {
        let version = trace.version.clone().ok_or(RefreshError::BadOutput)?;
        let key = isolation::key(&prepared.program, &version);
        if isolation::is_refused(&self.paths.data_dir, &key) {
            trace.isolation = Some("failed");
            return Err(RefreshError::NotIsolated);
        }
        if isolation::is_verified(&self.paths.data_dir, &key) {
            trace.isolation = Some("verified");
            return Ok(());
        }
        let live_before = self
            .read_login_checked()
            .map_err(|_| RefreshError::Failed)?;
        if live_before.is_none() {
            trace.isolation = Some("no_live_login");
            return Err(RefreshError::NoLiveLogin);
        }
        let home = ScopedHome::create(&self.paths.data_dir).map_err(|_| RefreshError::Failed)?;
        let log = home.log_file().to_string_lossy().into_owned();
        let job = self.job_in(&home, prepared, form.args(&log), RUN_LIMIT)?;
        let out = self.refresh.runner.run(&job, &prepared.cancel);
        interrupted(&out)?;
        let Ok(live_after) = self.read_login_checked() else {
            drop(home);
            return Err(RefreshError::Failed);
        };
        let live_same = live_after.is_some() && same_login(&live_after, &live_before);
        let verdict = signed_out(&out, home.browser_called(), (self.deps.clock)());
        drop(home);
        if live_same && verdict && isolation::record(&self.paths.data_dir, &key) {
            trace.isolation = Some("probed");
            Ok(())
        } else {
            isolation::record_failed(&self.paths.data_dir, &key);
            trace.isolation = Some("failed");
            Err(RefreshError::NotIsolated)
        }
    }

    pub fn refresh_inactive_now(&self, id: &str) -> Result<RefreshDone, RefreshFailure> {
        let Ok(gate) = self.gate.try_lock() else {
            return Err(RefreshFailure::of(RefreshError::Busy.code()));
        };
        let result = self.refresh_gated(id);
        {
            let mut inner = lock(&self.inner);
            inner.refreshing = None;
            drop(gate);
        }
        match result {
            Ok(done) => Ok(done),
            Err(mut failed) => {
                let code = failed.error.code();
                failed.trace.error = Some(code);
                Err(RefreshFailure {
                    code,
                    trace: failed.trace.to_json(),
                })
            }
        }
    }

    fn refresh_gated(&self, id: &str) -> Result<RefreshDone, Box<Failed>> {
        let started = Instant::now();
        let prepared = self.prepare(id, started)?;
        let mut trace = Trace::default();
        let outcome = self.run_usage(&prepared, &mut trace);
        trace.millis = started.elapsed().as_millis() as u64;
        if let Err(error @ (RefreshError::TurnStarted | RefreshError::NotIsolated)) = &outcome {
            lock(&self.inner).refresh_off = Some(*error);
        }
        let tokens = prepared.home.tokens();
        trace.files = tokens.names.clone();
        let root = prepared.home.root().to_path_buf();
        let cancel = prepared.cancel.clone();
        let (saved, live_before) = (prepared.saved.clone(), prepared.live_before.clone());
        drop(prepared);
        let cleanup = scoped_home::clear(&root);
        trace.left_behind = cleanup.left_behind;
        trace.cleanup_retried = cleanup.retried;
        let Some(_op) = self.when_free(&cancel) else {
            let _ = self.settle_staged(id, &saved, &tokens.texts, &mut trace);
            return Err(Box::new(Failed {
                error: RefreshError::Cancelled,
                trace,
            }));
        };
        let safe = self.after_run(id, &saved, live_before, &tokens.texts, &mut trace);
        if let Err(error) = safe {
            return Err(Box::new(Failed { error, trace }));
        }
        match outcome {
            Ok(mut usage) => {
                let now = (self.deps.clock)();
                usage.fetched = now;
                let mut inner = lock(&self.inner);
                inner.usage.insert(id.to_string(), usage);
                self.keep_usage(&inner.usage);
                Ok(RefreshDone {
                    fetched: now,
                    source: cli_usage::SOURCE,
                    trace: trace.to_json(),
                })
            }
            Err(error) => Err(Box::new(Failed { error, trace })),
        }
    }

    fn when_free(&self, cancel: &AtomicBool) -> Option<MutexGuard<'_, ()>> {
        loop {
            if cancel.load(Ordering::SeqCst) {
                return None;
            }
            if let Ok(op) = self.op.try_lock() {
                return (!cancel.load(Ordering::SeqCst)).then_some(op);
            }
            std::thread::sleep(WAIT_FOR_LOCK);
        }
    }

    fn run_usage(
        &self,
        prepared: &Prepared,
        trace: &mut Trace,
    ) -> Result<crate::providers::usage::GroupedUsage, RefreshError> {
        let form = self.version_form(prepared, trace)?;
        trace.form = Some(form.name());
        self.isolation_check(prepared, form, trace)?;
        let log = prepared.home.log_file().to_string_lossy().into_owned();
        let out = self.refresh.runner.run(
            &self.job(prepared, form.args(&log), RUN_LIMIT)?,
            &prepared.cancel,
        );
        trace.exit = out.exit;
        interrupted(&out)?;
        if prepared.home.browser_called() {
            return Err(RefreshError::SignIn);
        }
        let object = serde_json::from_slice::<Value>(&out.stdout)
            .ok()
            .filter(Value::is_object);
        if let Some(root) = &object {
            tripwire_numbers(root, trace);
        }
        if form == Form::Print && out.exit == Some(0) && object.is_none() {
            return Err(RefreshError::TurnStarted);
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        let result = cli_usage::interpret(out.exit, &out.stdout, &stderr, (self.deps.clock)());
        if result.is_err() {
            trace.detail = cli_usage::failure_detail(&stderr, &out.stdout);
        }
        result
    }

    fn after_run(
        &self,
        id: &str,
        staged: &str,
        live_before: Option<String>,
        afters: &[String],
        trace: &mut Trace,
    ) -> Result<(), RefreshError> {
        trace.live_unchanged = self
            .read_login_checked()
            .is_ok_and(|after| same_login(&after, &live_before));
        let settled = self.settle_staged(id, staged, afters, trace);
        if !trace.live_unchanged {
            return Err(RefreshError::LiveChanged);
        }
        settled
    }

    pub(super) fn settle_staged(
        &self,
        id: &str,
        staged: &str,
        afters: &[String],
        trace: &mut Trace,
    ) -> Result<(), RefreshError> {
        self.settle(id, staged, afters, trace, true)
    }

    pub(super) fn settle(
        &self,
        id: &str,
        staged: &str,
        afters: &[String],
        trace: &mut Trace,
        only_inactive: bool,
    ) -> Result<(), RefreshError> {
        trace.identity_ok = true;
        let parsed: Vec<&String> = afters
            .iter()
            .filter(|text| serde_json::from_str::<Value>(text).is_ok_and(|value| value.is_object()))
            .collect();
        if parsed.is_empty() {
            return Ok(());
        }
        trace.identity_ok = parsed
            .iter()
            .all(|text| login::account_in(text).is_some_and(|a| a.id == id));
        if !trace.identity_ok {
            return Err(RefreshError::WrongAccount);
        }
        let differs = |key: &str| {
            parsed
                .iter()
                .any(|text| token_value(text, key) != token_value(staged, key))
        };
        trace.access_changed = differs("access_token");
        trace.expiry_changed = differs("expiry");
        let rotated = parsed
            .iter()
            .find(|text| {
                refresh_token_of(text).is_some_and(|new| refresh_token_of(staged) != Some(new))
            })
            .copied();
        trace.refresh_changed = rotated.is_some();
        if let Some(text) = rotated {
            trace.rotation_saved = self.write_back(id, staged, text, only_inactive);
        }
        Ok(())
    }

    fn write_back(&self, id: &str, staged: &str, after: &str, only_inactive: bool) -> bool {
        let inactive = !only_inactive
            || self
                .capture_checked()
                .is_ok_and(|active| active.as_deref() != Some(id));
        let unchanged = matches!(self.saved_copy(id), Ok(Some(saved)) if saved == staged);
        inactive && unchanged && self.save_copy(id, after).is_ok()
    }
}

pub(super) fn same_login(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => match (login::account_in(x), login::account_in(y)) {
            (Some(p), Some(q)) => {
                p.id == q.id && p.email == q.email && refresh_token_of(x) == refresh_token_of(y)
            }
            _ => x == y,
        },
        _ => false,
    }
}

fn signed_out(out: &AgyOutput, browser_called: bool, now: f64) -> bool {
    let stderr = String::from_utf8_lossy(&out.stderr);
    match cli_usage::interpret(out.exit, &out.stdout, &stderr, now) {
        Err(RefreshError::SignIn) => {
            browser_called || cli_usage::names_missing_login(&stderr, &out.stdout)
        }
        Err(RefreshError::TurnStarted) | Ok(_) => false,
        Err(_) => browser_called,
    }
}

fn interrupted(out: &AgyOutput) -> Result<(), RefreshError> {
    if out.cancelled {
        Err(RefreshError::Cancelled)
    } else if out.timed_out {
        Err(RefreshError::Timeout)
    } else if out.not_started {
        Err(RefreshError::Failed)
    } else if out.over_cap {
        Err(RefreshError::BadOutput)
    } else {
        Ok(())
    }
}

#[cfg(all(test, unix))]
#[path = "refresh_tests.rs"]
mod tests;
