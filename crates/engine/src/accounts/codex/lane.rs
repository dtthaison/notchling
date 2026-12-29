use super::delegate::{self, Gate, SeatError};
use super::{auth_path, lock, login, CodexStore};
use crate::delegate::options::Tool;
use crate::delegate::quota_switch::try_gate;
use crate::organizations::{Kind, Organizations};
use notchling_platform::files::{ensure_private_dir, write_private_no_follow};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, MutexGuard, TryLockError, Weak};
use std::time::{Duration, Instant};

pub use super::lane_pending::{
    clear_pending_session, clear_pending_start, complete_pending_start, mark_pending_start_failed,
    now_stamp, pending_blocks_session, real_sessions, record_pending_start, settle_pending_starts,
    PendingStart, Settled, StartBlock, StartPlaces, PENDING_DOC, PENDING_VERSION, START_WINDOW,
};
pub use super::lane_record::{
    bound_record, drop_session_account, forget_session, read_record, record_turn,
    record_turn_pruning, session_account, session_lane, session_record, set_session_account,
    set_session_account_pruning, BrokenLane, LaneRecord, Recorded, SessionLane, DAMAGED_DOC,
    MAX_SESSIONS, MAX_TURNS, RECORD_DOC, RECORD_VERSION,
};

pub const OP_WAIT: Duration = Duration::from_secs(2);

const SHARED_LINKS: [&str; 4] = ["sessions", "prompts", "skills", "AGENTS.md"];
const SHARED_EXTRAS: [&str; 3] = ["prompts", "skills", "AGENTS.md"];
static NONCE: AtomicU64 = AtomicU64::new(0);

pub fn home(state: &Path, account: &str) -> Option<PathBuf> {
    crate::delegate::quota_switch::lane_dir(state, Tool::Codex, account)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountIssue {
    Removed,
    SignedOut,
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneError {
    Busy,
    StoreBusy,
    Lock,
    Unsupported,
    Unsaved,
    Files,
    Full,
    Unavailable,
    InvalidInput,
}

impl From<SeatError> for LaneError {
    fn from(error: SeatError) -> Self {
        match error {
            SeatError::Busy => LaneError::Busy,
            SeatError::Lock => LaneError::Lock,
            SeatError::Unsupported => LaneError::Unsupported,
            SeatError::Unsaved => LaneError::Unsaved,
            SeatError::Files => LaneError::Files,
        }
    }
}

impl fmt::Display for LaneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LaneError::Busy => f.write_str("account login is busy"),
            LaneError::StoreBusy => f.write_str("account store is busy"),
            LaneError::Lock => f.write_str("account lock could not be checked"),
            LaneError::Unsupported => f.write_str("process environment cannot be read"),
            LaneError::Unsaved => f.write_str("renewed login could not be saved"),
            LaneError::Files => f.write_str("private lane files failed"),
            LaneError::Full => f.write_str("lane record is full"),
            LaneError::Unavailable => f.write_str("lane is unavailable"),
            LaneError::InvalidInput => f.write_str("invalid lane input"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneFallback {
    LinksUnsupported,
}

#[derive(Debug)]
pub struct LaneLease {
    pub(super) id: String,
    pub(super) account: String,
    pub(super) dir: PathBuf,
    pub(super) token: Arc<()>,
    pub(super) blocked: Vec<String>,
    pub(super) shared_sessions: bool,
}

impl LaneLease {
    pub fn home(&self) -> &Path {
        &self.dir
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    pub fn blocked_links(&self) -> &[String] {
        &self.blocked
    }

    pub fn shared_sessions(&self) -> bool {
        self.shared_sessions
    }
}

#[derive(Debug)]
pub enum LaneStart {
    Shared { home: PathBuf },
    Private(LaneLease),
    Fallback { home: PathBuf, reason: LaneFallback },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneEnded {
    StillInUse { remaining: usize },
    Cleaned { renewed: bool },
    Deferred,
}

pub(super) struct ActiveLane {
    pub(super) _gate: Gate,
    pub(super) dir: PathBuf,
    pub(super) nonce: String,
    pub(super) tokens: Vec<Weak<()>>,
    pub(super) procs: Vec<(u32, u64)>,
    pub(super) blocked: Vec<String>,
    pub(super) shared_sessions: bool,
}

impl ActiveLane {
    fn has_live_token(&self) -> bool {
        self.tokens.iter().any(|token| token.strong_count() > 0)
    }

    fn release_token(&mut self, token: &Arc<()>) -> usize {
        let ptr = Arc::as_ptr(token);
        self.tokens
            .retain(|entry| entry.strong_count() > 0 && !std::ptr::eq(entry.as_ptr(), ptr));
        self.tokens.len()
    }
}

enum LinkOutcome {
    Linked,
    Removed,
    Kept,
    Blocked(String),
}

pub fn force_file_auth_store(raw: Option<&str>) -> Option<Vec<u8>> {
    let text = raw.unwrap_or("");
    let updated =
        crate::install::toml_edit::set_raw(text, None, "cli_auth_credentials_store", "\"file\"")
            .ok()?;
    toml::from_str::<toml::Table>(&updated).ok()?;
    Some(updated.into_bytes())
}

fn next_nonce() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(
        "{:x}-{:x}-{:x}",
        std::process::id(),
        nanos,
        NONCE.fetch_add(1, Ordering::SeqCst)
    )
}

#[cfg(unix)]
fn make_link(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
fn make_link(_target: &Path, _link: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "links unsupported",
    ))
}

fn points_into_shared(link: &Path, shared: &Path) -> bool {
    let Ok(dest) = fs::read_link(link) else {
        return false;
    };
    let abs = if dest.is_absolute() {
        dest
    } else {
        link.parent()
            .map_or(dest.clone(), |parent| parent.join(&dest))
    };
    let has_parent_dir = abs
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir));
    if !has_parent_dir && abs.starts_with(shared) {
        return true;
    }
    let Ok(real_shared) = shared.canonicalize() else {
        return false;
    };
    if !has_parent_dir && abs.starts_with(&real_shared) {
        return true;
    }
    if let Ok(real_dest) = abs.canonicalize() {
        return real_dest.starts_with(&real_shared);
    }
    abs.parent()
        .and_then(|parent| parent.canonicalize().ok())
        .is_some_and(|parent| parent.starts_with(&real_shared))
}

fn unlink_if_symlink(link: &Path, shared: &Path) -> LinkOutcome {
    let name = || {
        link.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    match fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if !points_into_shared(link, shared) {
                return LinkOutcome::Kept;
            }
            match fs::remove_file(link) {
                Ok(()) => LinkOutcome::Removed,
                Err(_) => LinkOutcome::Blocked(name()),
            }
        }
        Ok(_) => LinkOutcome::Removed,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => LinkOutcome::Removed,
        Err(_) => LinkOutcome::Blocked(name()),
    }
}

pub(in crate::accounts::codex) fn remove_shared_links(
    dir: &Path,
    shared: &Path,
) -> Result<(), LaneError> {
    for name in SHARED_LINKS {
        if let LinkOutcome::Blocked(_) = unlink_if_symlink(&dir.join(name), shared) {
            return Err(LaneError::Files);
        }
    }
    Ok(())
}

fn ensure_link(target: &Path, link: &Path, shared: &Path, name: &str) -> LinkOutcome {
    match fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if fs::read_link(link).is_ok_and(|dest| dest == target) {
                return LinkOutcome::Linked;
            }
            if !points_into_shared(link, shared) {
                return LinkOutcome::Blocked(name.to_owned());
            }
            if fs::remove_file(link).is_err() {
                return LinkOutcome::Blocked(name.to_owned());
            }
        }
        Ok(meta) if meta.is_dir() => {
            let empty = fs::read_dir(link).is_ok_and(|mut entries| entries.next().is_none());
            if !empty || fs::remove_dir(link).is_err() {
                return LinkOutcome::Blocked(name.to_owned());
            }
        }
        Ok(_) => return LinkOutcome::Blocked(name.to_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return LinkOutcome::Blocked(name.to_owned()),
    }
    match make_link(target, link) {
        Ok(()) => LinkOutcome::Linked,
        Err(_) => LinkOutcome::Blocked(name.to_owned()),
    }
}

pub(super) fn sessions_dir(home: &Path) -> PathBuf {
    home.join("sessions")
}

fn link_sessions(shared: &Path, private: &Path, same_org: bool) -> LinkOutcome {
    let link = private.join("sessions");
    if !same_org {
        let outcome = unlink_if_symlink(&link, shared);
        if fs::symlink_metadata(&link).is_err() {
            let _ = ensure_private_dir(&link);
        }
        return outcome;
    }
    let shared_sessions = sessions_dir(shared);
    if ensure_private_dir(&shared_sessions).is_err() {
        return LinkOutcome::Blocked("sessions".to_owned());
    }
    ensure_link(&shared_sessions, &link, shared, "sessions")
}

fn sync_shared_links(shared: &Path, private: &Path, same_org: bool) -> Vec<String> {
    let mut blocked = Vec::new();
    if let LinkOutcome::Blocked(name) = link_sessions(shared, private, same_org) {
        blocked.push(name);
    }
    for name in SHARED_EXTRAS {
        let link = private.join(name);
        let outcome = if same_org {
            ensure_link(&shared.join(name), &link, shared, name)
        } else {
            unlink_if_symlink(&link, shared)
        };
        if let LinkOutcome::Blocked(item) = outcome {
            blocked.push(item);
        }
    }
    blocked
}

fn check_auth_private(dir: &Path) -> Result<(), LaneError> {
    for name in ["auth.json", "auth.lock"] {
        if fs::symlink_metadata(dir.join(name)).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(LaneError::Files);
        }
    }
    Ok(())
}

fn copy_lane_settings(shared: &Path, private: &Path) -> Result<(), LaneError> {
    let config_raw = match fs::read(shared.join("config.toml")) {
        Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| LaneError::Files)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return Err(LaneError::Files),
    };
    let config = force_file_auth_store(config_raw.as_deref()).ok_or(LaneError::Files)?;
    write_private_no_follow(&private.join("config.toml"), &config).map_err(|_| LaneError::Files)?;
    delegate::copy_models_cache(shared, private).ok_or(LaneError::Files)
}

impl CodexStore {
    pub(super) fn lane_holds_dir(&self, dir: &Path) -> bool {
        lock(&self.lanes).values().any(|lane| lane.dir == dir)
    }

    pub(super) fn lane_procs(&self) -> Vec<(u32, u64)> {
        lock(&self.lanes)
            .values()
            .flat_map(|lane| lane.procs.iter().copied())
            .collect()
    }

    pub(super) fn lane_procs_in(&self, dir: &Path) -> Vec<(u32, u64)> {
        lock(&self.lanes)
            .values()
            .filter(|lane| lane.dir == dir)
            .flat_map(|lane| lane.procs.iter().copied())
            .collect()
    }

    pub fn note_lane_child(&self, lease: &LaneLease, pid: u32, start: u64) -> bool {
        let mut lanes = lock(&self.lanes);
        let Some(lane) = lanes.get_mut(&lease.id) else {
            return false;
        };
        if lane.dir != lease.dir {
            return false;
        }
        if !lane.procs.contains(&(pid, start)) {
            lane.procs.push((pid, start));
        }
        true
    }

    pub fn note_lane_child_auto(&self, lease: &LaneLease, pid: u32) -> bool {
        let Some(start) = self.deps.procs.start_of(pid) else {
            return false;
        };
        self.note_lane_child(lease, pid, start)
    }

    pub fn classify_file_error(&self, id: &str) -> AccountIssue {
        let known = lock(&self.inner).accounts.iter().any(|a| a.id == id);
        if !known {
            return AccountIssue::Removed;
        }
        match self.saved_checked(id) {
            Ok(None) | Err(crate::accounts::generic_password::KeychainError::Damaged) => {
                AccountIssue::SignedOut
            }
            Ok(Some(bytes)) if login::identity(&bytes).is_none() => AccountIssue::SignedOut,
            _ => AccountIssue::Unavailable,
        }
    }

    pub fn account_issue(&self, id: &str) -> Option<AccountIssue> {
        let known = lock(&self.inner).accounts.iter().any(|a| a.id == id);
        if !known {
            return Some(AccountIssue::Removed);
        }
        match self.saved_checked(id) {
            Ok(Some(bytes)) if login::identity(&bytes).is_some() => None,
            Ok(None)
            | Ok(Some(_))
            | Err(crate::accounts::generic_password::KeychainError::Damaged) => {
                Some(AccountIssue::SignedOut)
            }
            Err(_) => Some(AccountIssue::Unavailable),
        }
    }

    pub fn saved_organization(&self, id: &str) -> Option<Option<String>> {
        lock(&self.inner)
            .accounts
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.organization.clone())
    }

    pub fn procs_read_env(&self) -> bool {
        self.deps.procs.reads_env()
    }

    pub fn lanes_supported(&self) -> bool {
        cfg!(unix) && self.deps.procs.reads_env()
    }

    fn drop_abandoned_lane(&self, id: &str, dir: &Path, nonce: &str) {
        let mut lanes = lock(&self.lanes);
        let still_abandoned = lanes
            .get(id)
            .is_some_and(|lane| lane.dir == dir && lane.nonce == nonce && !lane.has_live_token());
        if still_abandoned {
            let _ = lanes.remove(id);
        }
    }

    pub(super) fn sweep_abandoned_lanes(&self) {
        let candidates: Vec<(String, PathBuf, String)> = lock(&self.lanes)
            .iter()
            .filter(|(_, lane)| !lane.has_live_token())
            .map(|(id, lane)| (id.clone(), lane.dir.clone(), lane.nonce.clone()))
            .collect();
        for (id, dir, nonce) in candidates {
            let finished = match self.finish_seat_locked(&id, &dir, &nonce, true) {
                Ok(finished) => finished,
                Err(SeatError::Files) => {
                    self.drop_abandoned_lane(&id, &dir, &nonce);
                    continue;
                }
                Err(_) => continue,
            };
            if !finished.cleaned {
                continue;
            }
            self.drop_abandoned_lane(&id, &dir, &nonce);
        }
    }

    fn try_lock_op(&self, wait: Duration) -> Option<MutexGuard<'_, ()>> {
        let deadline = Instant::now() + wait;
        loop {
            match self.op.try_lock() {
                Ok(guard) => return Some(guard),
                Err(TryLockError::Poisoned(err)) => return Some(err.into_inner()),
                Err(TryLockError::WouldBlock) => {
                    if Instant::now() >= deadline {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }

    fn live_active_id(&self) -> Result<Option<String>, LaneError> {
        let cached = lock(&self.inner).active.clone();
        let live = fs::read(auth_path(&self.paths.home))
            .ok()
            .and_then(|bytes| login::identity(&bytes))
            .map(|who| who.id);
        match (cached, live) {
            (Some(c), Some(l)) if c == l => Ok(Some(l)),
            (Some(_), _) => Err(LaneError::Busy),
            (None, l) => Ok(l),
        }
    }

    fn all_accounts_same_organization(&self, active_id: &str, id: &str) -> bool {
        let orgs = Organizations::new(&self.paths.data_dir);
        let view = orgs.view();
        if view.is_closed() {
            return false;
        }
        let mut fields: std::collections::BTreeMap<String, Option<String>> =
            std::collections::BTreeMap::new();
        for account in &lock(&self.inner).accounts {
            fields.insert(
                Kind::Codex.normal(&account.id),
                account.organization.clone(),
            );
        }
        if let Some(listing) = orgs.listing(Kind::Codex) {
            for (key, field) in listing {
                fields.insert(key, field);
            }
        }
        fields.entry(Kind::Codex.normal(active_id)).or_insert(None);
        fields.entry(Kind::Codex.normal(id)).or_insert(None);
        let target_key = Kind::Codex.normal(id);
        let target = view.resolve(
            Kind::Codex,
            &target_key,
            fields.get(&target_key).and_then(Option::as_deref),
        );
        if !target.known {
            return false;
        }
        fields.iter().all(|(key, field)| {
            let resolved = view.resolve(Kind::Codex, key, field.as_deref());
            resolved.known && resolved.id == target.id
        })
    }

    pub fn begin_turn(&self, id: &str, account: &str) -> Result<LaneStart, LaneError> {
        self.begin_turn_with_wait(id, account, cfg!(unix), OP_WAIT)
    }

    #[cfg(test)]
    pub(in crate::accounts::codex) fn begin_turn_mode(
        &self,
        id: &str,
        account: &str,
        links_supported: bool,
    ) -> Result<LaneStart, LaneError> {
        self.begin_turn_with_wait(id, account, links_supported, OP_WAIT)
    }

    pub(in crate::accounts::codex) fn begin_turn_with_wait(
        &self,
        id: &str,
        account: &str,
        links_supported: bool,
        wait: Duration,
    ) -> Result<LaneStart, LaneError> {
        if id.is_empty() || account.is_empty() {
            return Err(LaneError::InvalidInput);
        }
        let _op = self.try_lock_op(wait).ok_or(LaneError::StoreBusy)?;
        let active = self.live_active_id()?;
        if active.as_deref() == Some(id) {
            return Ok(LaneStart::Shared {
                home: self.paths.home.clone(),
            });
        }
        if !links_supported {
            return Ok(LaneStart::Fallback {
                home: self.paths.home.clone(),
                reason: LaneFallback::LinksUnsupported,
            });
        }
        let dir = home(&self.paths.state_dir, account).ok_or(LaneError::InvalidInput)?;
        let gate_dir =
            delegate::home(&self.paths.state_dir, account).ok_or(LaneError::InvalidInput)?;
        let active_id = active.ok_or(LaneError::Unavailable)?;
        let same_org = self.all_accounts_same_organization(&active_id, id);

        let existing = lock(&self.lanes).get(id).map(|lane| lane.dir.clone());
        if let Some(active_dir) = existing {
            if active_dir != dir {
                return Err(LaneError::Busy);
            }
            check_auth_private(&dir)?;
            if !same_org {
                remove_shared_links(&dir, &self.paths.home)?;
            }
            copy_lane_settings(&self.paths.home, &dir)?;
            let blocked = sync_shared_links(&self.paths.home, &dir, same_org);
            if !same_org && !blocked.is_empty() {
                return Err(LaneError::Files);
            }
            let shared_sessions = same_org && !blocked.iter().any(|name| name == "sessions");
            let token = Arc::new(());
            let mut lanes = lock(&self.lanes);
            let Some(lane) = lanes.get_mut(id) else {
                return Err(LaneError::Unavailable);
            };
            lane.tokens.retain(|entry| entry.strong_count() > 0);
            lane.tokens.push(Arc::downgrade(&token));
            lane.blocked.clone_from(&blocked);
            lane.shared_sessions = shared_sessions;
            return Ok(LaneStart::Private(LaneLease {
                id: id.to_owned(),
                account: account.to_owned(),
                dir,
                token,
                blocked,
                shared_sessions,
            }));
        }

        check_auth_private(&dir)?;
        let gate = try_gate(&gate_dir, Tool::Codex, true)
            .map(Gate)
            .map_err(|e| match e {
                fs::TryLockError::WouldBlock => LaneError::Busy,
                fs::TryLockError::Error(_) => LaneError::Lock,
            })?;
        if !self.deps.procs.reads_env() {
            return Err(LaneError::Unsupported);
        }
        if !same_org {
            remove_shared_links(&dir, &self.paths.home)?;
        }
        copy_lane_settings(&self.paths.home, &dir)?;
        let run_nonce = next_nonce();
        self.prepare_seat_locked(id, &dir, &run_nonce, true)?;
        let blocked = sync_shared_links(&self.paths.home, &dir, same_org);
        if !same_org && !blocked.is_empty() {
            let _ = self.finish_seat_locked(id, &dir, &run_nonce, true);
            return Err(LaneError::Files);
        }
        let shared_sessions = same_org && !blocked.iter().any(|name| name == "sessions");
        let token = Arc::new(());
        lock(&self.lanes).insert(
            id.to_owned(),
            ActiveLane {
                _gate: gate,
                dir: dir.clone(),
                nonce: run_nonce,
                tokens: vec![Arc::downgrade(&token)],
                procs: Vec::new(),
                blocked: blocked.clone(),
                shared_sessions,
            },
        );
        Ok(LaneStart::Private(LaneLease {
            id: id.to_owned(),
            account: account.to_owned(),
            dir,
            token,
            blocked,
            shared_sessions,
        }))
    }

    pub fn end_turn(&self, lease: LaneLease) -> Result<LaneEnded, LaneError> {
        self.end_turn_with_wait(lease, OP_WAIT)
    }

    pub(in crate::accounts::codex) fn end_turn_with_wait(
        &self,
        lease: LaneLease,
        wait: Duration,
    ) -> Result<LaneEnded, LaneError> {
        {
            let mut lanes = lock(&self.lanes);
            let Some(lane) = lanes.get_mut(&lease.id) else {
                return Err(LaneError::Unavailable);
            };
            if lane.dir != lease.dir {
                return Err(LaneError::Unavailable);
            }
            let other_live = lane.tokens.iter().any(|entry| {
                entry.strong_count() > 0 && !std::ptr::eq(entry.as_ptr(), Arc::as_ptr(&lease.token))
            });
            if other_live {
                let remaining = lane.release_token(&lease.token);
                return Ok(LaneEnded::StillInUse { remaining });
            }
        }
        let Some(_op) = self.try_lock_op(wait) else {
            let mut lanes = lock(&self.lanes);
            let Some(lane) = lanes.get_mut(&lease.id) else {
                return Err(LaneError::Unavailable);
            };
            if lane.dir != lease.dir {
                return Err(LaneError::Unavailable);
            }
            let remaining = lane.release_token(&lease.token);
            if remaining > 0 {
                return Ok(LaneEnded::StillInUse { remaining });
            }
            return Ok(LaneEnded::Deferred);
        };
        let nonce = {
            let mut lanes = lock(&self.lanes);
            let Some(lane) = lanes.get_mut(&lease.id) else {
                return Err(LaneError::Unavailable);
            };
            if lane.dir != lease.dir {
                return Err(LaneError::Unavailable);
            }
            let remaining = lane.release_token(&lease.token);
            if remaining > 0 {
                return Ok(LaneEnded::StillInUse { remaining });
            }
            lane.nonce.clone()
        };
        let finished = match self.finish_seat_locked(&lease.id, &lease.dir, &nonce, true) {
            Ok(finished) => finished,
            Err(SeatError::Busy) => return Ok(LaneEnded::Deferred),
            Err(SeatError::Files) => {
                self.drop_abandoned_lane(&lease.id, &lease.dir, &nonce);
                return Err(LaneError::Files);
            }
            Err(err) => return Err(err.into()),
        };
        if !finished.cleaned {
            return Ok(LaneEnded::Deferred);
        }
        self.drop_abandoned_lane(&lease.id, &lease.dir, &nonce);
        Ok(LaneEnded::Cleaned {
            renewed: finished.renewed,
        })
    }
}
