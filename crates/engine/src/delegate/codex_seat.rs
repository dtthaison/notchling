use super::super::deps::Deps;
use super::super::options::{Options, Tool};
use super::super::outcome::Outcome;
use super::super::pool::{self, PoolAccount};
use super::super::quota_switch::{try_gate, AccountQuota};
use super::super::{codex_run, continue_run};
use super::quota_run::Prepared;
use crate::accounts::codex::store::delegate::{home, request};
use crate::tools::codex::list::find_rollout;
use crate::transcript::util::now_secs;
use notchling_locale::delegate as words;
use notchling_platform::files::{ensure_private_dir, write_private_no_follow};
use std::fs::{self, File, TryLockError};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Choice {
    pub private: bool,
    pub no_room: bool,
    pub skipped: Vec<(String, String)>,
}

pub(super) fn select(options: &Options, deps: &Deps, prepared: &mut Prepared, deadline: Instant) {
    let Some(pool) = &deps.pool else { return };
    let mut rows = pool.accounts(Tool::Codex, deadline);
    let Some(active) = rows.iter().find(|row| row.active) else {
        return;
    };
    if prepared
        .account
        .as_ref()
        .is_none_or(|a| a.account != active.id)
    {
        return;
    }
    let now = deps.quota.as_ref().map_or_else(now_secs, |s| s.now());
    let model = options.model.as_deref().unwrap_or_default();
    let room = super::quota_run::refusal(options, deps, prepared).is_none();
    for row in &mut rows {
        row.label.clone_from(&row.id);
        if row.active && room {
            row.hits.clear();
        }
        if let Some(reason) = skipped(row, model, room, now) {
            prepared.choice.skipped.push((row.id.clone(), reason));
        }
    }
    let active_ok = rows
        .iter()
        .any(|row| row.active && skipped(row, model, room, now).is_none());
    if active_ok {
        return;
    }
    let Some(best) = pool::rank(Tool::Codex, model, &rows, None, room, now).best else {
        prepared.choice.no_room = true;
        prepared.account = None;
        return;
    };
    prepared.choice.private = !best.active;
    prepared.account = rows
        .into_iter()
        .find(|row| row.id == best.id)
        .map(|row| AccountQuota {
            account: row.id,
            hits: row.hits,
        });
}

fn skipped(row: &PoolAccount, model: &str, room: bool, now: f64) -> Option<String> {
    if row.off {
        Some(words::pool_off(&row.id))
    } else if row.signed_out {
        Some(words::codex_signed_out(&row.id))
    } else if !row.reachable {
        Some(words::codex_unavailable(&row.id))
    } else if (row.active && !room)
        || row
            .hits
            .iter()
            .any(|hit| hit.applies(Tool::Codex, model, now))
        || row.used().is_some_and(|used| used >= pool::FULL_AT)
    {
        Some(words::codex_full(&row.id))
    } else {
        row.capped(Tool::Codex, model)
    }
}

fn take(dir: &Path, deps: &Deps, deadline: Instant) -> Option<File> {
    while Instant::now() < deadline && !deps.stop.load(Ordering::SeqCst) {
        match try_gate(dir, Tool::Codex, true) {
            Ok(file) => return Some(file),
            Err(TryLockError::WouldBlock) => std::thread::park_timeout(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(50)),
            ),
            Err(TryLockError::Error(_)) => break,
        }
    }
    None
}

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

pub(super) fn run_private(
    options: &Options,
    deps: &Deps,
    account: &str,
    deadline: Instant,
    restart: &mut Option<Options>,
) -> Outcome {
    let failure = || {
        let mut out = Outcome::new(Tool::Codex);
        out.error = Some(words::codex_home_failed(account));
        out.code = Some("login_prepare_failed".into());
        out.timed_out = Instant::now() >= deadline;
        out
    };
    let Some(switch) = &deps.quota_switch else {
        return failure();
    };
    let Some(dir) = deps.quota.as_ref().and_then(|s| home(&s.dir, account)) else {
        return failure();
    };
    let Some(_guard) = take(&dir, deps, deadline) else {
        return failure();
    };
    if !request(&dir, false) || !switch.codex_home(account, false, deadline) {
        return failure();
    }
    let mut next = options.clone();
    if let Some(session) = options.session.as_deref() {
        if (restart.is_some() || find_rollout(&dir.join("sessions"), session).is_none())
            && copy_session(&deps.codex_home, &dir, session).is_none()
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
        codex_run::run_in(&next, deps, Some(&dir))
    };
    if !request(&dir, true)
        || !switch.codex_home(account, true, Instant::now() + Duration::from_secs(30))
    {
        out.error = Some(words::codex_save_failed(account));
        out.code = Some("login_save_failed".into());
    }
    out
}
