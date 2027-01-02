use crate::contract::{self, Failure};
use crate::delegate_agent_view::from_session;
use crate::delegate_claude_cli::ByRule;
use notchling_engine::bridge::net::crypto::{hex, random_bytes};
use notchling_engine::delegate::agy_trust::Files;
use notchling_engine::delegate::command::NoTurn;
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::outcome::{Outcome, NO_TURN};
use notchling_engine::delegate::role_models::NEW_CHOICE;
use notchling_engine::delegate::watchdog::STALLED;
use notchling_local_api::wire::ops::{DELEGATE_AGY_ACCOUNT, DELEGATE_AGY_DONE};
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(crate) const CALL: Duration = Duration::from_secs(30);
const CLAIM_BUSY_WAIT: Duration = Duration::from_secs(10);
const BUSY: &str = "busy";
const EMPTY_SETTINGS: &str = "{}\n";

#[derive(Clone, Debug, PartialEq)]
pub struct AgyTarget {
    pub program: Option<String>,
    pub id: String,
    pub email: String,
    pub home: PathBuf,
    pub claim: String,
}

pub(crate) type Call<'a> = dyn FnMut(&str, Value) -> Result<Value, Failure> + 'a;

pub struct Places<'a> {
    pub real_home: &'a Path,
    pub agy_dir: &'a Path,
    pub cargo_home: Option<&'a Path>,
}

pub(crate) const STALE_TEMP_SECS: u64 = 600;

pub(crate) fn wants_agy(args: &[String]) -> bool {
    args.first().and_then(|a| Tool::from_name(a)) == Some(Tool::Agy)
}

pub(crate) fn refusal_failure(reply: &Value) -> Option<Failure> {
    let refused = reply.get("refused")?;
    let text = |key: &str| {
        refused
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let code = text("code");
    let mut failure = Failure::new(
        contract::REFUSED,
        if code.is_empty() { "refused" } else { &code },
        text("message"),
    );
    failure.resets_at = refused.get("resetsAt").and_then(Value::as_f64);
    failure.waiting_since = refused.get("waitingSince").and_then(Value::as_i64);
    Some(failure)
}

pub(crate) fn target_of(reply: &Value) -> Result<Option<AgyTarget>, Failure> {
    if let Some(failure) = refusal_failure(reply) {
        return Err(failure);
    }
    if reply.get("active").and_then(Value::as_bool) == Some(true) {
        return Ok(None);
    }
    let text = |key: &str| reply.get(key).and_then(Value::as_str).map(str::to_string);
    match (text("id"), text("email"), text("home"), text("claim")) {
        (Some(id), Some(email), Some(home), Some(claim)) => Ok(Some(AgyTarget {
            program: text("program"),
            id,
            email,
            home: PathBuf::from(home),
            claim,
        })),
        _ => Err(Failure::failed("The daemon named no Antigravity account.")),
    }
}

pub(crate) fn socket_call(
    socket: &Path,
    timeout: Duration,
) -> impl FnMut(&str, Value) -> Result<Value, Failure> + '_ {
    move |op, args| {
        let mut client = Client::connect_with_timeout(
            socket,
            ClientKind::Cli,
            env!("CARGO_PKG_VERSION"),
            timeout,
        )
        .map_err(|e| Failure::from_client(Some(op), e))?;
        client
            .call(op, from_session(args))
            .map_err(|e| Failure::from_client(Some(op), e))
    }
}

#[derive(Clone, Default)]
pub(crate) struct Turn(Arc<Mutex<Option<Arc<File>>>>);

impl Turn {
    pub(crate) fn take(&self) -> Option<Arc<File>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    pub(crate) fn hold<'a>(
        &self,
        mut call: impl FnMut(&str, Value) -> Result<Value, Failure> + 'a,
        wait: impl Fn() -> Result<Option<Arc<File>>, Failure> + 'a,
    ) -> impl FnMut(&str, Value) -> Result<Value, Failure> + 'a {
        let kept = self.clone();
        let mut asking_again = None;
        move |op, args| {
            if op != DELEGATE_AGY_ACCOUNT || args["choice"] != NEW_CHOICE {
                return call(op, args);
            }
            drop(kept.take());
            let turn = match asking_again.take() {
                Some(turn) => turn,
                None => wait()?,
            };
            let reply = call(op, args)?;
            match reply.get("refused") {
                None => *kept.0.lock().unwrap_or_else(|e| e.into_inner()) = turn,
                Some(refused) if refused["code"] == BUSY => asking_again = Some(turn),
                Some(_) => {}
            }
            Ok(reply)
        }
    }
}

pub(crate) fn no_turn(none: NoTurn) -> Failure {
    Failure::new(contract::REFUSED, NO_TURN, none.why())
}

pub(crate) const LEASE_MARGIN: Duration = Duration::from_secs(300);
pub(crate) const MAX_TRIES: usize = 3;
pub(crate) const MIN_RETRY_SECS: u64 = 5;
const RUN_FILES: [&str; 3] = ["brain", "conversations", "logs"];

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub account: String,
    pub model: Option<String>,
    pub base: Vec<String>,
    pub timeout: Duration,
    pub(crate) rule: Option<ByRule>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Seat {
    Login(AgyTarget),
    Active { id: Option<String>, email: String },
}

impl Seat {
    pub(crate) fn login(&self) -> Option<&AgyTarget> {
        match self {
            Seat::Login(target) => Some(target),
            Seat::Active { .. } => None,
        }
    }

    fn email(&self) -> &str {
        match self {
            Seat::Login(target) => &target.email,
            Seat::Active { email, .. } => email,
        }
    }
}

pub(crate) fn job_of(args: &[String], cwd: &Path, real_home: &Path, deps: &Deps) -> Option<Job> {
    if !wants_agy(args) {
        return None;
    }
    let parsed = notchling_engine::delegate::options::parse(args, cwd, Some(real_home)).ok()?;
    let account = parsed.account.clone()?;
    Some(Job {
        account,
        model: parsed.options.model.clone(),
        base: notchling_engine::delegate::options::to_args(&parsed),
        timeout: parsed.options.timeout,
        rule: deps
            .new_choice
            .then(|| ByRule::of(&parsed, deps.caller_tool)),
    })
}

pub(crate) fn is_auto(account: &str) -> bool {
    let account = account.trim();
    account.is_empty() || account == "auto"
}

fn ask_args(
    (account, model, rule): (&str, Option<&str>, Option<&ByRule>),
    skip: &[String],
    lease: Duration,
) -> Value {
    let mut args = json!({
        "account": account,
        "pid": std::process::id(),
        "lease": lease.saturating_add(LEASE_MARGIN).as_secs(),
    });
    if let Some(model) = model {
        args["model"] = json!(model);
    }
    if !skip.is_empty() {
        args["skip"] = json!(skip);
    }
    if let Some(rule) = rule {
        rule.tell(&mut args);
    }
    args
}

pub(crate) fn seat(
    call: &mut Call<'_>,
    (account, job): (&str, &Job),
    skip: &[String],
    lease: Duration,
) -> Result<Seat, Failure> {
    let asked = (account, job.model.as_deref(), job.rule.as_ref());
    let allowed = || std::time::Instant::now() + lease.min(CLAIM_BUSY_WAIT);
    let mut until = job.rule.is_none().then(allowed);
    let reply = loop {
        let reply = call(DELEGATE_AGY_ACCOUNT, ask_args(asked, skip, lease))?;
        let deadline = *until.get_or_insert_with(allowed);
        if reply["refused"]["code"] != BUSY || std::time::Instant::now() >= deadline {
            break reply;
        }
        std::thread::park_timeout(
            deadline
                .saturating_duration_since(std::time::Instant::now())
                .min(Duration::from_millis(50)),
        );
    };
    let text = |key: &str| reply.get(key).and_then(Value::as_str).map(str::to_string);
    Ok(match target_of(&reply)? {
        Some(target) => Seat::Login(target),
        None => Seat::Active {
            id: text("id"),
            email: text("email").unwrap_or_default(),
        },
    })
}

pub(crate) fn release(call: &mut Call<'_>, target: &AgyTarget) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        let Ok(reply) = call(
            DELEGATE_AGY_DONE,
            json!({"id":target.id,"claim":target.claim}),
        ) else {
            return false;
        };
        if reply["code"] != "busy" || std::time::Instant::now() >= deadline {
            return reply["ok"] == true;
        }
        std::thread::park_timeout(Duration::from_millis(25));
    }
}

fn refused_link(path: &Path) -> std::io::Error {
    std::io::Error::other(format!("{} is a symbolic link", path.display()))
}

fn enter_dir(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(refused_link(path)),
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(std::io::Error::other(format!(
            "{} is not a folder",
            path.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::create_dir(path),
        Err(e) => Err(e),
    }
}

fn open_source(from: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    options.open(from)
}

fn no_link_below(base: &Path, to: &Path) -> std::io::Result<()> {
    let Some(parent) = to.parent() else {
        return Err(std::io::Error::other("no folder"));
    };
    let below = parent
        .strip_prefix(base)
        .map_err(|_| std::io::Error::other(format!("{} is outside", to.display())))?;
    let mut walked = base.to_path_buf();
    for part in below.components() {
        walked.push(part);
        let meta = std::fs::symlink_metadata(&walked)?;
        if meta.file_type().is_symlink() {
            return Err(refused_link(&walked));
        }
        if !meta.is_dir() {
            return Err(std::io::Error::other(format!(
                "{} is not a folder",
                walked.display()
            )));
        }
    }
    Ok(())
}

fn temp_prefix(name: &std::ffi::OsStr) -> String {
    format!(".{}.nl-", name.to_string_lossy())
}

#[cfg(unix)]
fn ours(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.uid() == unsafe { libc::geteuid() }
}

#[cfg(not(unix))]
fn ours(_meta: &std::fs::Metadata) -> bool {
    true
}

fn remove_stale_temps(folder: &Path, prefix: &str) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(prefix) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let old = meta
            .modified()
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age.as_secs() >= STALE_TEMP_SECS);
        if meta.is_file() && ours(&meta) && old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn same_stream(source: &mut std::fs::File, size: u64, to: &Path) -> std::io::Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    let mut existing = match open_source(to) {
        Ok(file) => file,
        Err(_) => return Ok(false),
    };
    let Ok(existing_meta) = existing.metadata() else {
        return Ok(false);
    };
    if !existing_meta.is_file() || existing_meta.len() != size {
        return Ok(false);
    }
    let (mut left, mut right) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    let equal = loop {
        match source.read(&mut left) {
            Ok(0) => break true,
            Ok(n) if existing.read_exact(&mut right[..n]).is_ok() && left[..n] == right[..n] => {}
            _ => break false,
        }
    };
    source.seek(SeekFrom::Start(0))?;
    Ok(equal)
}

pub(crate) fn copy_new(from: &Path, base: &Path, to: &Path) -> std::io::Result<bool> {
    no_link_below(base, to)?;
    let mut source = open_source(from)?;
    let source_meta = source.metadata()?;
    if !source_meta.is_file() {
        return Err(std::io::Error::other("source is not a regular file"));
    }
    let replace = match std::fs::symlink_metadata(to) {
        Ok(old) => {
            let newer = source_meta
                .modified()
                .ok()
                .zip(old.modified().ok())
                .is_some_and(|(new, old)| new > old);
            if !old.is_file() || !newer || same_stream(&mut source, source_meta.len(), to)? {
                return Ok(false);
            }
            true
        }
        Err(_) => false,
    };
    let (Some(name), Some(folder)) = (to.file_name(), to.parent()) else {
        return Err(std::io::Error::other("no file name"));
    };
    let prefix = temp_prefix(name);
    remove_stale_temps(folder, &prefix);
    let random = random_bytes(12).map_err(|_| std::io::Error::other("no random source"))?;
    let temp = folder.join(format!("{prefix}{}", hex(&random)));
    let mut target = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let written = std::io::copy(&mut source, &mut target).and_then(|_| target.sync_all());
    drop(target);
    let placed = written
        .and_then(|()| no_link_below(base, to))
        .and_then(|()| {
            if !replace {
                return std::fs::hard_link(&temp, to);
            }
            if !std::fs::symlink_metadata(to)?.is_file() {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            std::fs::rename(&temp, to)
        });
    let _ = std::fs::remove_file(&temp);
    match placed {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

fn copy_tree(from: &Path, base: &Path, to: &Path, errors: &mut Vec<String>) -> usize {
    if let Err(e) = enter_dir(to) {
        errors.push(e.to_string());
        return 0;
    }
    let entries = match std::fs::read_dir(from) {
        Ok(entries) => entries,
        Err(e) => {
            errors.push(format!("{}: {e}", from.display()));
            return 0;
        }
    };
    let mut copied = 0;
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copied += copy_tree(&entry.path(), base, &target, errors);
        } else if kind.is_file() {
            match copy_new(&entry.path(), base, &target) {
                Ok(true) => copied += 1,
                Ok(false) => {}
                Err(e) => errors.push(format!("{}: {e}", entry.path().display())),
            }
        }
    }
    copied
}

pub(crate) fn keep_run_files(scoped_agy: &Path, real_agy: &Path) -> (usize, Vec<String>) {
    let mut copied = 0;
    let mut errors: Vec<String> = Vec::new();
    for name in RUN_FILES {
        let from = scoped_agy.join(name);
        let is_dir = std::fs::symlink_metadata(&from).is_ok_and(|meta| meta.is_dir());
        if !is_dir {
            continue;
        }
        if let Err(e) = std::fs::create_dir_all(real_agy) {
            errors.push(e.to_string());
            break;
        }
        copied += copy_tree(&from, real_agy, &real_agy.join(name), &mut errors);
    }
    (copied, errors)
}

pub(crate) fn finish(
    call: &mut Call<'_>,
    target: &AgyTarget,
    places: &Places<'_>,
    note: &mut dyn std::io::Write,
) -> bool {
    let scoped_agy = moved(places.agy_dir, places.real_home, &target.home);
    let (_, errors) = keep_run_files(&scoped_agy, places.agy_dir);
    if !errors.is_empty() {
        let _ = writeln!(
            note,
            "{}",
            notchling_locale::delegate::agy_files_not_kept(&errors.join("; "))
        );
    }
    release(call, target)
}

fn log_on(deps: &mut Deps, account: Option<String>) {
    if let Some(plans) = &mut deps.plans {
        plans.account = account;
    }
}

pub(crate) fn prepare_seat(
    call: &mut Call<'_>,
    deps: &mut Deps,
    job: &Job,
    places: &Places<'_>,
) -> Result<Seat, Failure> {
    let picked = seat(call, (&job.account, job), &[], job.timeout)?;
    match &picked {
        Seat::Login(target) => {
            if let Err(failure) = point_at(deps, target, places) {
                release(call, target);
                return Err(failure);
            }
        }
        Seat::Active { id, .. } => {
            deps.pool = None;
            deps.quota_switch = None;
            log_on(deps, id.clone());
        }
    }
    Ok(picked)
}

pub(crate) fn prepare(
    call: &mut Call<'_>,
    deps: &mut Deps,
    job: &Job,
    places: &Places<'_>,
) -> Result<Option<AgyTarget>, Failure> {
    Ok(match prepare_seat(call, deps, job, places)? {
        Seat::Login(target) => Some(target),
        Seat::Active { .. } => None,
    })
}

#[cfg(any(test, feature = "testkit"))]
pub fn begin(
    call: &mut Call<'_>,
    deps: &mut Deps,
    (args, cwd): (&[String], &Path),
    places: &Places<'_>,
) -> Result<Option<AgyTarget>, Failure> {
    let Some(job) = job_of(args, cwd, places.real_home, deps) else {
        return Ok(None);
    };
    prepare(call, deps, &job, places)
}

pub(crate) fn limit_hit(outcome: Option<&Outcome>) -> bool {
    outcome.is_some_and(crate::delegate_claude_cli::limit_hit)
}

pub(crate) type Rerun<'a> = dyn FnMut(&Seat, Duration, bool) -> Result<i32, Failure> + 'a;

const VALUE_FLAGS: [&str; 15] = [
    "--model",
    "--effort",
    "--folder",
    "--out",
    "--session",
    "--timeout",
    "--prompt-file",
    "--account",
    "--commands",
    "--reason",
    "--review-rounds",
    "--stall",
    "--disk-wait",
    "--for",
    "--waiting-since",
];

pub(crate) fn without_session(args: &[String]) -> Vec<String> {
    let mut kept = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--" && i > 0 {
            kept.extend(args[i..].iter().cloned());
            break;
        }
        let takes_value = i > 0
            && VALUE_FLAGS.contains(&a)
            && args.get(i + 1).is_some_and(|v| !v.starts_with("--"));
        let width = if takes_value { 2 } else { 1 };
        if a != "--session" || i == 0 {
            kept.extend(args[i..i + width].iter().cloned());
        }
        i += width;
    }
    kept
}

pub struct Runner<'a> {
    pub last: &'a dyn Fn() -> Option<Outcome>,
    pub run: &'a mut Rerun<'a>,
    pub left: &'a dyn Fn() -> Duration,
}

#[cfg(any(test, feature = "testkit"))]
pub fn follow(
    call: &mut Call<'_>,
    job: &Job,
    (first, code): (AgyTarget, i32),
    places: &Places<'_>,
    runner: Runner<'_>,
    note: &mut dyn std::io::Write,
) -> i32 {
    follow_seat(call, job, (Seat::Login(first), code), places, runner, note)
}

pub(crate) fn follow_seat(
    call: &mut Call<'_>,
    job: &Job,
    (first, code): (Seat, i32),
    places: &Places<'_>,
    runner: Runner<'_>,
    note: &mut dyn std::io::Write,
) -> i32 {
    let mut code = code;
    let mut current = first;
    let mut tried: Vec<String> = Vec::new();
    let mut stall_retried = false;
    loop {
        let last = (runner.last)();
        let hit = limit_hit(last.as_ref());
        let quiet = last
            .as_ref()
            .filter(|o| !hit && !stall_retried && o.code.as_deref() == Some(STALLED))
            .map(|o| o.quiet_secs.unwrap_or_default());
        let from = current.email().to_string();
        match &current {
            Seat::Login(target) => {
                finish(call, target, places, note);
                tried.push(target.id.clone());
            }
            Seat::Active { email, .. } => tried.push(email.clone()),
        }
        if !hit && quiet.is_none() {
            return code;
        }
        let left = (runner.left)();
        let stop =
            !is_auto(&job.account) || tried.len() >= MAX_TRIES || left.as_secs() < MIN_RETRY_SECS;
        if let Some(secs) =
            quiet.filter(|_| !stop && last.as_ref().is_some_and(|o| o.ended_unclean))
        {
            let _ = writeln!(
                note,
                "{}",
                notchling_locale::delegate::stalled_not_retried(&from, &(secs / 60).to_string())
            );
            return code;
        }
        let next = (!stop).then(|| seat(call, ("auto", job), &tried, left));
        let next = match next {
            Some(Ok(next)) => next,
            refused => {
                if hit {
                    let _ = writeln!(note, "{}", notchling_locale::delegate::agy_limit_hit(&from));
                }
                if let (Some(Err(why)), true) = (refused, job.rule.is_some()) {
                    let _ = writeln!(note, "{}", why.message);
                }
                return if hit { contract::BUSY } else { code };
            }
        };
        let to = next.email();
        let said = match quiet {
            Some(secs) => {
                stall_retried = true;
                notchling_locale::delegate::stalled_retried(&from, &(secs / 60).to_string(), to)
            }
            None => notchling_locale::delegate::agy_retried(&from, to),
        };
        let _ = writeln!(note, "{said}");
        match (runner.run)(&next, left, quiet.is_some()) {
            Ok(rerun) => code = rerun,
            Err(failure) => {
                if let Some(target) = next.login() {
                    finish(call, target, places, note);
                }
                return failure.exit;
            }
        }
        current = next;
    }
}

fn seed_conversation(real: &Path, private: &Path, session: &str) {
    if !notchling_engine::tools::codex::plan::valid_session_id(session) {
        return;
    }
    for folder in RUN_FILES {
        let from = real.join(folder);
        let to = private.join(folder);
        if !std::fs::symlink_metadata(&from).is_ok_and(|m| m.is_dir()) || enter_dir(&to).is_err() {
            continue;
        }
        let source = from.join(session);
        if std::fs::symlink_metadata(&source).is_ok_and(|m| m.is_dir()) {
            copy_tree(&source, private, &to.join(session), &mut Vec::new());
        }
        if folder == "conversations" {
            for ext in ["pb", "db"] {
                let file = source.with_extension(ext);
                if std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file()) {
                    let _ = copy_new(&file, private, &to.join(session).with_extension(ext));
                }
            }
        }
    }
}

pub(crate) fn private_home(
    socket: &Path,
    home: &Path,
    account: &str,
    options: &notchling_engine::delegate::options::Options,
    deps: &mut Deps,
) -> Result<notchling_engine::delegate::quota_switch::AgyFinish, String> {
    let agy_dir = deps
        .agy_media_root
        .parent()
        .ok_or_else(|| notchling_locale::delegate::agy_not_prepared().to_string())?
        .to_owned();
    let cargo = std::env::var_os("CARGO_HOME").map(PathBuf::from);
    let places = Places {
        real_home: home,
        agy_dir: &agy_dir,
        cargo_home: cargo.as_deref(),
    };
    let job = Job {
        base: Vec::new(),
        account: account.to_owned(),
        model: options.model.clone(),
        timeout: options.timeout,
        rule: None,
    };
    let mut call = socket_call(socket, options.timeout.min(CALL));
    let target = prepare(&mut call, deps, &job, &places)
        .map_err(|e| e.message)?
        .ok_or_else(|| notchling_locale::delegate::agy_not_prepared().to_string())?;
    let scoped = moved(&agy_dir, home, &target.home);
    if let Some(id) = &options.session {
        seed_conversation(&agy_dir, &scoped, id);
    }
    let socket = socket.to_owned();
    let home = home.to_owned();
    Ok(Box::new(move |out, note| {
        let places = Places {
            real_home: &home,
            agy_dir: &agy_dir,
            cargo_home: None,
        };
        let saved = finish(&mut socket_call(&socket, CALL), &target, &places, note);
        for media in &mut out.media {
            if let Ok(relative) = Path::new(media).strip_prefix(&scoped) {
                let dest = agy_dir.join(relative);
                if dest.is_file() {
                    *media = dest.to_string_lossy().into_owned();
                }
            }
        }
        saved
    }))
}

fn moved(path: &Path, real_home: &Path, scoped_home: &Path) -> PathBuf {
    match path.strip_prefix(real_home) {
        Ok(rest) => scoped_home.join(rest),
        Err(_) => scoped_home.join(".gemini").join("antigravity-cli"),
    }
}

fn seed_settings(real: &Path, scoped: &Path) -> std::io::Result<()> {
    if scoped.exists() {
        return Ok(());
    }
    let text = std::fs::read_to_string(real).unwrap_or_else(|_| EMPTY_SETTINGS.to_string());
    if let Some(dir) = scoped.parent() {
        std::fs::create_dir_all(dir)?;
    }
    notchling_platform::files::write_private(scoped, text.as_bytes())
        .map_err(|e| std::io::Error::other(e.to_string()))
}

fn seed_gitconfig(real_home: &Path, scoped_home: &Path) -> std::io::Result<()> {
    let texts: Vec<String> = [
        real_home.join(".gitconfig"),
        real_home.join(".config/git/config"),
    ]
    .iter()
    .filter_map(|path| std::fs::read_to_string(path).ok())
    .collect();
    let text = notchling_engine::delegate::agy_confine::minimal_gitconfig(&texts);
    std::fs::create_dir_all(scoped_home)?;
    notchling_platform::files::write_private(
        &scoped_home.join(notchling_engine::delegate::agy_confine::GITCONFIG),
        text.as_bytes(),
    )
    .map_err(|e| std::io::Error::other(e.to_string()))
}

pub(crate) fn real_cargo(cargo_home: Option<&Path>, real_home: &Path) -> PathBuf {
    match cargo_home {
        Some(path) if !path.as_os_str().is_empty() => path.to_path_buf(),
        _ => real_home.join(".cargo"),
    }
}

pub(crate) fn point_at(
    deps: &mut Deps,
    target: &AgyTarget,
    places: &Places<'_>,
) -> Result<(), Failure> {
    let scoped_agy = moved(places.agy_dir, places.real_home, &target.home);
    let settings = scoped_agy.join("settings.json");
    seed_settings(&places.agy_dir.join("settings.json"), &settings)
        .map_err(|_| Failure::failed(notchling_locale::delegate::agy_not_prepared()))?;
    seed_gitconfig(places.real_home, &target.home)
        .and_then(|()| {
            notchling_engine::delegate::agy_confine::seed_cargo(
                &real_cargo(places.cargo_home, places.real_home),
                &target.home,
            )
        })
        .map_err(|_| Failure::failed(notchling_locale::delegate::agy_not_prepared()))?;
    deps.agy_home = Some(target.home.clone());
    if let Some(binary) = &target.program {
        deps.agy_binary = Some(binary.clone());
    }
    deps.pool = None;
    log_on(deps, Some(target.id.clone()));
    if let Some(switch) = deps.quota_switch.take() {
        let id = target.id.clone();
        let claim = target.claim.clone();
        deps.agy_reading = Some(std::sync::Arc::new(move |left| {
            switch.agy_reading(&id, &claim, left)
        }));
    }
    deps.quota = None;
    deps.agy_media_root = scoped_agy.join("brain");
    deps.agy_trust = deps.agy_trust.take().map(|files| Files {
        claude_json: files.claude_json,
        settings,
    });
    Ok(())
}

pub(crate) fn rerun_deps(
    mut deps: Deps,
    quota: std::sync::Arc<dyn notchling_engine::delegate::quota_switch::QuotaSwitch>,
    seen: notchling_engine::delegate::deps::OutcomeSeen,
    seat: &Seat,
    places: &Places<'_>,
) -> Result<Deps, Failure> {
    deps.pool = None;
    deps.quota_switch = None;
    deps.outcome_seen = Some(seen);
    match seat {
        Seat::Login(target) => {
            deps.quota_switch = Some(quota);
            point_at(&mut deps, target, places)?;
        }
        Seat::Active { id, .. } => log_on(&mut deps, id.clone()),
    }
    Ok(deps)
}

#[cfg(test)]
#[path = "agy_cli_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "agy_cli_choice_tests.rs"]
mod choice_tests;
