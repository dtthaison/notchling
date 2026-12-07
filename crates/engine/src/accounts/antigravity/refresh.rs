use crate::accounts::antigravity::refresh_run::SystemAgy;
use super::*;
use crate::accounts::antigravity::cli_usage::{self, Form, RefreshError};
use crate::accounts::antigravity::scoped_home::ScopedHome;
use crate::providers::{RefreshDone, RefreshFailure};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const COOLDOWN: f64 = 60.0;
pub const RUN_LIMIT: Duration = Duration::from_secs(90);
pub const VERSION_LIMIT: Duration = Duration::from_secs(10);
const PS_ARGS: [&str; 2] = ["-axo", "etime=,command="];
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

pub type EnvLookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub(super) struct Refreshing {
    pub cancel: Arc<AtomicBool>,
}

pub(super) struct RefreshParts {
    pub runner: Arc<dyn AgyRunner>,
    pub env: EnvLookup,
}

impl RefreshParts {
    pub(super) fn system() -> RefreshParts {
        RefreshParts {
            runner: Arc::new(SystemAgy),
            env: Arc::new(|name| std::env::var(name).ok()),
        }
    }
}

#[derive(Default)]
struct Trace {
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
}

impl Trace {
    fn to_json(&self) -> Value {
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
        })
    }
}

struct Failed {
    error: RefreshError,
    trace: Trace,
}

impl From<RefreshError> for Failed {
    fn from(error: RefreshError) -> Failed {
        Failed {
            error,
            trace: Trace::default(),
        }
    }
}

struct Prepared {
    program: PathBuf,
    saved: String,
    live_before: Option<String>,
    home: ScopedHome,
    cancel: Arc<AtomicBool>,
}

fn token_value(login: &str, key: &str) -> Option<Value> {
    serde_json::from_str::<Value>(login)
        .ok()?
        .pointer(&format!("/token/{key}"))
        .cloned()
}

fn refresh_token_of(login: &str) -> Option<String> {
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

pub(super) fn agy_started(ps: &str, now: f64) -> Vec<f64> {
    ps.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let etime = words.next()?;
            let program = words.next()?;
            (program.rsplit('/').next() == Some("agy"))
                .then(|| parse_etime(etime).map(|s| now - s))
                .flatten()
        })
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
        self.refresh = RefreshParts { runner, env };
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
        if let Some(off) = lock(&self.inner).refresh_off {
            return Err(off);
        }
        self.capture();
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
        if same_email || inner.busy || inner.adding {
            return Err(if same_email {
                RefreshError::InUse
            } else {
                RefreshError::Busy
            });
        }
        if inner
            .last_refresh
            .get(id)
            .is_some_and(|at| now - at < COOLDOWN)
        {
            return Err(RefreshError::Cooldown);
        }
        let left = inner.left_at.get(id).copied();
        drop(inner);
        let Some(ps) = self.deps.procs.capture(
            "/bin/ps",
            &PS_ARGS,
            Duration::from_secs(10),
        ) else {
            return Err(RefreshError::InUse);
        };
        let started = agy_started(&ps, now);
        let in_use = match left {
            None => !started.is_empty(),
            Some(at) => started.iter().any(|s| *s < at + 2.0),
        };
        if in_use {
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

    fn prepare(&self, id: &str) -> Result<Prepared, RefreshError> {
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
        let live_before = self.read_login();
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
        })
    }

    fn job(&self, prepared: &Prepared, args: Vec<String>, limit: Duration) -> AgyJob {
        AgyJob {
            program: prepared.program.clone(),
            args,
            env: prepared.home.env(self.refresh.env.as_ref()),
            cwd: prepared.home.work(),
            limit,
        }
    }

    fn version_form(&self, prepared: &Prepared, trace: &mut Trace) -> Result<Form, RefreshError> {
        let out = self.refresh.runner.run(
            &self.job(prepared, vec!["--version".to_string()], VERSION_LIMIT),
            &prepared.cancel,
        );
        interrupted(&out)?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        let version = cli_usage::parse_version(&text).ok_or(RefreshError::BadOutput)?;
        trace.version = Some(format!("{}.{}.{}", version.0, version.1, version.2));
        cli_usage::form_for(version)
    }

    pub fn refresh_inactive_now(&self, id: &str) -> Result<RefreshDone, RefreshFailure> {
        let Ok(gate) = self.gate.try_lock() else {
            return Err(RefreshFailure::of(RefreshError::Busy.code()));
        };
        let result = self.refresh_gated(id);
        drop(gate);
        lock(&self.inner).refreshing = None;
        match result {
            Ok(done) => Ok(done),
            Err(failed) => Err(RefreshFailure {
                code: failed.error.code(),
                trace: failed.trace.to_json(),
            }),
        }
    }

    fn refresh_gated(&self, id: &str) -> Result<RefreshDone, Failed> {
        let started = Instant::now();
        let prepared = self.prepare(id)?;
        let mut trace = Trace::default();
        let outcome = self.run_usage(&prepared, &mut trace);
        trace.millis = started.elapsed().as_millis() as u64;
        let tokens = prepared.home.tokens();
        trace.files = tokens.names.clone();
        let root = prepared.home.root().to_path_buf();
        let cancel = prepared.cancel.clone();
        let (saved, live_before) = (prepared.saved.clone(), prepared.live_before.clone());
        drop(prepared);
        trace.left_behind = root.exists();
        let Some(_op) = self.when_free(&cancel) else {
            return Err(Failed {
                error: RefreshError::Cancelled,
                trace,
            });
        };
        let safe = self.after_run(id, &saved, live_before, tokens.text, &mut trace);
        if let Err(error) = safe {
            return Err(Failed { error, trace });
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
            Err(error) => {
                if error == RefreshError::TurnStarted {
                    lock(&self.inner).refresh_off = Some(error);
                    eprintln!("antigravity: refresh is off, agy started a turn instead of reading limits");
                }
                Err(Failed { error, trace })
            }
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
        let log = prepared.home.log_file().to_string_lossy().into_owned();
        let out = self.refresh.runner.run(
            &self.job(prepared, form.args(&log), RUN_LIMIT),
            &prepared.cancel,
        );
        trace.exit = out.exit;
        interrupted(&out)?;
        if prepared.home.browser_called() {
            return Err(RefreshError::SignIn);
        }
        if let Ok(root) = serde_json::from_slice::<Value>(&out.stdout) {
            tripwire_numbers(&root, trace);
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        cli_usage::interpret(out.exit, &out.stdout, &stderr, (self.deps.clock)())
    }

    fn after_run(
        &self,
        id: &str,
        staged: &str,
        live_before: Option<String>,
        after: Option<String>,
        trace: &mut Trace,
    ) -> Result<(), RefreshError> {
        trace.live_unchanged = self.read_login() == live_before;
        if !trace.live_unchanged {
            lock(&self.inner).refresh_off = Some(RefreshError::LiveChanged);
            eprintln!("antigravity: refresh is off, the live login changed during a refresh");
            return Err(RefreshError::LiveChanged);
        }
        trace.identity_ok = true;
        let Some(after) = after else {
            return Ok(());
        };
        let Ok(parsed) = serde_json::from_str::<Value>(&after) else {
            return Ok(());
        };
        if !parsed.is_object() {
            return Ok(());
        }
        trace.identity_ok = login::account_in(&after).is_some_and(|a| a.id == id);
        if !trace.identity_ok {
            eprintln!("antigravity: a refresh read a login for another account, nothing was stored");
            return Err(RefreshError::WrongAccount);
        }
        trace.access_changed = token_value(&after, "access_token") != token_value(staged, "access_token");
        trace.expiry_changed = token_value(&after, "expiry") != token_value(staged, "expiry");
        let rotated = refresh_token_of(&after).filter(|new| refresh_token_of(staged).as_deref() != Some(new));
        trace.refresh_changed = rotated.is_some();
        if rotated.is_some() {
            trace.rotation_saved = self.write_back(id, staged, &after);
            eprintln!(
                "antigravity: a refresh rotated the refresh token, saved: {}",
                trace.rotation_saved
            );
        }
        Ok(())
    }

    fn write_back(&self, id: &str, staged: &str, after: &str) -> bool {
        self.capture();
        let inactive = lock(&self.inner).active.as_deref() != Some(id);
        let unchanged = matches!(self.saved_copy(id), Ok(Some(saved)) if saved == staged);
        inactive && unchanged && self.save_copy(id, after).is_ok()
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

#[cfg(test)]
#[path = "refresh_tests.rs"]
mod tests;
