use super::super::deps::Deps;
use super::super::options::{Options, Tool};
use super::super::outcome::Outcome;
use super::super::{codex_run, continue_run};
use crate::accounts::codex::store::delegate::request;
use crate::tools::codex::list::find_rollout;
use notchling_locale::delegate as words;
use notchling_platform::files::{ensure_private_dir, write_private_no_follow};
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

fn copy_session(shared: &Path, private: &Path, id: &str) -> Option<()> {
    let sessions = shared.join("sessions");
    let source = find_rollout(&sessions, id)?;
    let metadata = fs::symlink_metadata(&source).ok()?;
    if !metadata.is_file()
        || metadata.len() > 64 * 1024 * 1024
        || !source
            .canonicalize()
            .ok()?
            .starts_with(sessions.canonicalize().ok()?)
    {
        return None;
    }
    let mut dir = private.to_owned();
    for part in source.parent()?.strip_prefix(shared).ok()?.iter() {
        dir.push(part);
        ensure_private_dir(&dir).ok()?;
        if !fs::symlink_metadata(&dir).ok()?.is_dir() {
            return None;
        }
    }
    let dest = dir.join(source.file_name()?);
    write_private_no_follow(&dest, &fs::read(source).ok()?).ok()
}

pub(super) fn run(
    options: &Options,
    deps: &Deps,
    account: &str,
    dir: &Path,
    deadline: Instant,
    restart: &mut Option<Options>,
    failure: impl Fn() -> Outcome,
) -> Outcome {
    let Some(switch) = &deps.quota_switch else {
        return failure();
    };
    if !request(dir, false) || !switch.codex_home(account, false, deadline) {
        return failure();
    }
    let mut next = options.clone();
    if let Some(session) = options.session.as_deref() {
        if (restart.is_some() || find_rollout(&dir.join("sessions"), session).is_none())
            && copy_session(&deps.codex_home, dir, session).is_none()
        {
            next = restart
                .take()
                .unwrap_or_else(|| continue_run::restart(options, &Outcome::new(Tool::Codex)));
        }
    }
    next.timeout = deadline.saturating_duration_since(Instant::now());
    let mut out = if next.timeout.is_zero() || deps.stop.load(Ordering::SeqCst) {
        failure()
    } else {
        codex_run::run_in(&next, deps, Some(dir))
    };
    if !request(dir, true)
        || !switch.codex_home(account, true, Instant::now() + Duration::from_secs(30))
    {
        out.error = Some(words::codex_save_failed(account));
        out.code = Some("login_save_failed".into());
    }
    out
}
