use crate::contract::{self, Failure};
use notchling_engine::delegate::agy_trust::Files;
use notchling_engine::delegate::deps::Deps;
use notchling_engine::delegate::options::Tool;
use notchling_engine::delegate::outcome::Outcome;
use notchling_local_api::wire::ops::{DELEGATE_AGY_ACCOUNT, DELEGATE_AGY_DONE};
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(crate) const CALL: Duration = Duration::from_secs(30);
const EMPTY_SETTINGS: &str = "{}\n";

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AgyTarget {
    pub id: String,
    pub email: String,
    pub home: PathBuf,
    pub claim: String,
}

pub(crate) type Call<'a> = dyn FnMut(&str, Value) -> Result<Value, Failure> + 'a;

pub(crate) struct Places<'a> {
    pub real_home: &'a Path,
    pub agy_dir: &'a Path,
}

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
    Some(Failure::new(
        contract::REFUSED,
        if code.is_empty() { "refused" } else { &code },
        text("message"),
    ))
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
            .call(op, args)
            .map_err(|e| Failure::from_client(Some(op), e))
    }
}

pub(crate) const LEASE_MARGIN: Duration = Duration::from_secs(300);
pub(crate) const MAX_TRIES: usize = 3;
pub(crate) const MIN_RETRY_SECS: u64 = 5;
const RUN_FILES: [&str; 3] = ["brain", "conversations", "logs"];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Job {
    pub account: String,
    pub model: Option<String>,
    pub base: Vec<String>,
    pub timeout: Duration,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Seat {
    Login(AgyTarget),
    Active(String),
}

pub(crate) fn job_of(args: &[String], cwd: &Path, real_home: &Path) -> Option<Job> {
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
    })
}

pub(crate) fn is_auto(account: &str) -> bool {
    let account = account.trim();
    account.is_empty() || account == "auto"
}

fn ask_args(account: &str, model: Option<&str>, skip: &[String], lease: Duration) -> Value {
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
    args
}

pub(crate) fn seat(
    call: &mut Call<'_>,
    (account, model): (&str, Option<&str>),
    skip: &[String],
    lease: Duration,
) -> Result<Seat, Failure> {
    let reply = call(DELEGATE_AGY_ACCOUNT, ask_args(account, model, skip, lease))?;
    Ok(match target_of(&reply)? {
        Some(target) => Seat::Login(target),
        None => Seat::Active(
            reply
                .get("email")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        ),
    })
}

pub(crate) fn release(call: &mut Call<'_>, target: &AgyTarget) {
    let _ = call(
        DELEGATE_AGY_DONE,
        json!({"id": target.id, "claim": target.claim}),
    );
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

pub(crate) fn copy_new(from: &Path, to: &Path) -> std::io::Result<bool> {
    if std::fs::symlink_metadata(to).is_ok() {
        return Ok(false);
    }
    let mut source = open_source(from)?;
    let Some(name) = to.file_name() else {
        return Err(std::io::Error::other("no file name"));
    };
    let temp = to.with_file_name(format!(
        ".{}.nl-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    let mut target = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let written = std::io::copy(&mut source, &mut target).and_then(|_| target.sync_all());
    drop(target);
    let placed = written.and_then(|()| std::fs::hard_link(&temp, to));
    let _ = std::fs::remove_file(&temp);
    match placed {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

fn copy_tree(from: &Path, to: &Path, errors: &mut Vec<String>) -> usize {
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
            copied += copy_tree(&entry.path(), &target, errors);
        } else if kind.is_file() {
            match copy_new(&entry.path(), &target) {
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
        copied += copy_tree(&from, &real_agy.join(name), &mut errors);
    }
    (copied, errors)
}

pub(crate) fn finish(
    call: &mut Call<'_>,
    target: &AgyTarget,
    places: &Places<'_>,
    note: &mut dyn std::io::Write,
) {
    let scoped_agy = moved(places.agy_dir, places.real_home, &target.home);
    let (_, errors) = keep_run_files(&scoped_agy, places.agy_dir);
    if !errors.is_empty() {
        let _ = writeln!(
            note,
            "{}",
            notchling_locale::delegate::agy_files_not_kept(&errors.join("; "))
        );
    }
    release(call, target);
}

pub(crate) fn prepare(
    call: &mut Call<'_>,
    deps: &mut Deps,
    job: &Job,
    places: &Places<'_>,
) -> Result<Option<AgyTarget>, Failure> {
    let Seat::Login(target) = seat(call, (&job.account, job.model.as_deref()), &[], job.timeout)?
    else {
        return Ok(None);
    };
    if let Err(failure) = point_at(deps, &target, places) {
        release(call, &target);
        return Err(failure);
    }
    Ok(Some(target))
}

#[cfg(test)]
pub(crate) fn begin(
    call: &mut Call<'_>,
    deps: &mut Deps,
    (args, cwd): (&[String], &Path),
    places: &Places<'_>,
) -> Result<Option<AgyTarget>, Failure> {
    let Some(job) = job_of(args, cwd, places.real_home) else {
        return Ok(None);
    };
    prepare(call, deps, &job, places)
}

pub(crate) fn limit_hit(outcome: Option<&Outcome>) -> bool {
    outcome.is_some_and(crate::delegate_claude_cli::limit_hit)
}

pub(crate) type Rerun<'a> = dyn FnMut(Option<&AgyTarget>, Duration) -> Result<i32, Failure> + 'a;

pub(crate) struct Runner<'a> {
    pub last: &'a dyn Fn() -> Option<Outcome>,
    pub run: &'a mut Rerun<'a>,
    pub left: &'a dyn Fn() -> Duration,
}

pub(crate) fn follow(
    call: &mut Call<'_>,
    job: &Job,
    (first, code): (AgyTarget, i32),
    places: &Places<'_>,
    runner: Runner<'_>,
    note: &mut dyn std::io::Write,
) -> i32 {
    let mut code = code;
    let mut current = Seat::Login(first);
    let mut tried: Vec<String> = Vec::new();
    loop {
        let hit = limit_hit((runner.last)().as_ref());
        let from = match &current {
            Seat::Login(target) => {
                finish(call, target, places, note);
                tried.push(target.id.clone());
                target.email.clone()
            }
            Seat::Active(email) => {
                tried.push(email.clone());
                email.clone()
            }
        };
        if !hit {
            return code;
        }
        let left = (runner.left)();
        let stop =
            !is_auto(&job.account) || tried.len() >= MAX_TRIES || left.as_secs() < MIN_RETRY_SECS;
        let next = if stop {
            None
        } else {
            seat(call, ("auto", job.model.as_deref()), &tried, left).ok()
        };
        let Some(next) = next else {
            let _ = writeln!(note, "{}", notchling_locale::delegate::agy_limit_hit(&from));
            return contract::BUSY;
        };
        let to = match &next {
            Seat::Login(target) => target.email.clone(),
            Seat::Active(email) => email.clone(),
        };
        let _ = writeln!(
            note,
            "{}",
            notchling_locale::delegate::agy_retried(&from, &to)
        );
        let target = match &next {
            Seat::Login(target) => Some(target),
            Seat::Active(_) => None,
        };
        match (runner.run)(target, left) {
            Ok(rerun) => code = rerun,
            Err(failure) => {
                if let Some(target) = target {
                    finish(call, target, places, note);
                }
                return failure.exit;
            }
        }
        current = next;
    }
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
                &places.real_home.join(".cargo"),
                &target.home,
            )
        })
        .map_err(|_| Failure::failed(notchling_locale::delegate::agy_not_prepared()))?;
    deps.agy_home = Some(target.home.clone());
    deps.quota_switch = None;
    deps.agy_media_root = scoped_agy.join("brain");
    deps.agy_trust = deps.agy_trust.take().map(|files| Files {
        claude_json: files.claude_json,
        settings,
    });
    Ok(())
}

#[cfg(test)]
#[path = "delegate_agy_cli_tests.rs"]
mod tests;
