use super::super::codex_target::lost;
use super::super::deps::Deps;
use super::super::options::{Options, Tool};
use super::super::outcome::Outcome;
use super::super::{codex_run, continue_run, network_again};
use crate::accounts::codex::store::delegate::request;
use crate::tools::codex::list::find_rollout;
use crate::words::delegate as words;
use notchling_platform::files::{ensure_private_dir, write_private_no_follow};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static NONCE: AtomicU64 = AtomicU64::new(0);
use std::time::{Duration, Instant};

fn modified(path: &Path) -> Option<std::time::SystemTime> {
    fs::symlink_metadata(path).ok()?.modified().ok()
}

pub(super) fn copied_back(private: &Path, shared: &Path, id: &str) -> bool {
    let Some(own) = find_rollout(&private.join("sessions"), id) else {
        return false;
    };
    match copy_session(private, shared, id, false) {
        Some(true) => true,
        Some(false) => {
            find_rollout(&shared.join("sessions"), id).is_some_and(|kept| same(&own, &kept))
        }
        None => false,
    }
}

fn same(one: &Path, other: &Path) -> bool {
    use std::io::Read;
    let open = |path: &Path| {
        let file = fs::File::open(path).ok()?;
        let metadata = file.metadata().ok().filter(|m| m.is_file())?;
        Some((file, metadata.len()))
    };
    let (Some((mut one, size)), Some((mut other, other_size))) = (open(one), open(other)) else {
        return false;
    };
    if size != other_size {
        return false;
    }
    let (mut left, mut right) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        match one.read(&mut left) {
            Ok(0) => return true,
            Ok(n) if other.read_exact(&mut right[..n]).is_ok() && left[..n] == right[..n] => {}
            _ => return false,
        }
    }
}

pub(super) fn copy_session(from: &Path, to: &Path, id: &str, private: bool) -> Option<bool> {
    let sessions = from.join("sessions");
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
    let mut dir = to.to_owned();
    for part in source.parent()?.strip_prefix(from).ok()?.iter() {
        dir.push(part);
        if private {
            ensure_private_dir(&dir).ok()?;
        } else {
            fs::create_dir_all(&dir).ok()?;
        }
        if !fs::symlink_metadata(&dir).ok()?.is_dir() {
            return None;
        }
    }
    let name = source.file_name()?.to_str()?;
    let dest = dir.join(name);
    let target = find_rollout(&to.join("sessions"), id).unwrap_or_else(|| dest.clone());
    if modified(&target).is_some_and(|at| Some(at) >= metadata.modified().ok()) {
        return Some(false);
    }
    if fs::symlink_metadata(&target).is_ok_and(|m| !m.is_file()) {
        return None;
    }
    let part = target.with_file_name(format!(".{name}.part"));
    write_private_no_follow(&part, &fs::read(&source).ok()?).ok()?;
    fs::rename(&part, &target).ok()?;
    Some(true)
}

pub(super) fn run(
    options: &Options,
    deps: &Deps,
    account: &str,
    seat: (&Path, &fs::File),
    deadline: Instant,
    (restart, err): (&mut Option<Options>, &mut dyn std::io::Write),
    failure: impl Fn() -> Outcome,
) -> Outcome {
    let dir = seat.0;
    let Some(switch) = &deps.quota_switch else {
        return failure();
    };
    let nonce = format!(
        "{:x}-{:x}-{:x}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
        NONCE.fetch_add(1, Ordering::SeqCst)
    );
    let finish = || {
        request(dir, true, &nonce)
            && switch.codex_home(
                account,
                true,
                &nonce,
                Instant::now() + Duration::from_secs(30),
            )
    };
    if !request(dir, false, &nonce) || !switch.codex_home(account, false, &nonce, deadline) {
        finish();
        return failure();
    }
    let mut next = options.clone();
    if let Some(session) = options.session.as_deref() {
        let have = find_rollout(&dir.join("sessions"), session).is_some();
        if copy_session(&deps.codex_home, dir, session, true).is_none()
            && (restart.is_some() || !have)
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
        let once = |options: &Options, _: &mut dyn std::io::Write| {
            codex_run::run_in(options, deps, Some(seat))
        };
        network_again::go_on(&next, deps, lost, &once, err)
    };
    let session = out.session.clone().or_else(|| next.session.clone());
    if session.is_some_and(|session| !copied_back(dir, &deps.codex_home, &session)) {
        out.warnings.push(words::codex_session_not_copied().into());
    }
    if !finish() {
        out.error = Some(words::codex_save_failed(account));
        out.code = Some("login_save_failed".into());
    }
    out
}

#[cfg(test)]
#[path = "codex_seat_tests.rs"]
mod tests;
