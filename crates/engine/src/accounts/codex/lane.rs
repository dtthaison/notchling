use super::delegate::{self, SeatError};
use super::{auth_path, lock, login, CodexStore};
use crate::delegate::options::Tool;
use crate::delegate::quota_switch::try_gate;
use crate::organizations::{Kind, Organizations};
use notchling_platform::files::{ensure_private_dir, write_private_no_follow};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const RECORD_FILE: &str = "codex-lanes.json";
pub const RECORD_VERSION: u32 = 1;
pub const MAX_TURNS: usize = 32;
pub const MAX_SESSIONS: usize = 512;

const SHARED_EXTRAS: [&str; 3] = ["prompts", "skills", "AGENTS.md"];
static NONCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneError {
    Busy,
    Lock,
    Unsupported,
    Unsaved,
    Files,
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
            LaneError::Lock => f.write_str("account lock could not be checked"),
            LaneError::Unsupported => f.write_str("process environment cannot be read"),
            LaneError::Unsaved => f.write_str("renewed login could not be saved"),
            LaneError::Files => f.write_str("private lane files failed"),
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
}

pub(super) struct ActiveLane {
    pub(super) _gate: File,
    pub(super) dir: PathBuf,
    pub(super) nonce: String,
    pub(super) count: usize,
    pub(super) blocked: Vec<String>,
    pub(super) shared_sessions: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionLane {
    pub session: String,
    pub account: String,
    #[serde(default)]
    pub turns: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneRecord {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub sessions: Vec<SessionLane>,
}

enum LinkOutcome {
    Linked,
    Removed,
    Blocked(String),
}

pub fn record_path(data_dir: &Path) -> PathBuf {
    data_dir.join(RECORD_FILE)
}

fn bound_record(mut record: LaneRecord) -> LaneRecord {
    record.version = RECORD_VERSION;
    record
        .sessions
        .retain(|entry| !entry.session.is_empty() && !entry.account.is_empty());
    for entry in &mut record.sessions {
        if entry.turns.len() > MAX_TURNS {
            let cut = entry.turns.len() - MAX_TURNS;
            entry.turns.drain(..cut);
        }
    }
    if record.sessions.len() > MAX_SESSIONS {
        let cut = record.sessions.len() - MAX_SESSIONS;
        record.sessions.drain(..cut);
    }
    record
}

pub fn read_record(data_dir: &Path) -> LaneRecord {
    let path = record_path(data_dir);
    let Ok(bytes) = fs::read(path) else {
        return LaneRecord {
            version: RECORD_VERSION,
            sessions: Vec::new(),
        };
    };
    let Ok(record) = serde_json::from_slice::<LaneRecord>(&bytes) else {
        return LaneRecord {
            version: RECORD_VERSION,
            sessions: Vec::new(),
        };
    };
    bound_record(record)
}

pub fn write_record(data_dir: &Path, record: &LaneRecord) -> Result<(), LaneError> {
    let bounded = bound_record(record.clone());
    let data = serde_json::to_vec(&bounded).map_err(|_| LaneError::Files)?;
    ensure_private_dir(data_dir).map_err(|_| LaneError::Files)?;
    write_private_no_follow(&record_path(data_dir), &data).map_err(|_| LaneError::Files)
}

pub fn session_account(data_dir: &Path, session: &str) -> Option<String> {
    if session.is_empty() {
        return None;
    }
    read_record(data_dir)
        .sessions
        .into_iter()
        .find(|entry| entry.session == session)
        .map(|entry| entry.account)
}

pub fn set_session_account(data_dir: &Path, session: &str, account: &str) -> Result<(), LaneError> {
    if session.is_empty() || account.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    let mut record = read_record(data_dir);
    let turns = record
        .sessions
        .iter()
        .position(|entry| entry.session == session)
        .map(|idx| record.sessions.remove(idx).turns)
        .unwrap_or_default();
    record.sessions.push(SessionLane {
        session: session.to_owned(),
        account: account.to_owned(),
        turns,
    });
    write_record(data_dir, &record)
}

pub fn record_turn(data_dir: &Path, session: &str, account: &str) -> Result<(), LaneError> {
    if session.is_empty() || account.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    let mut record = read_record(data_dir);
    let mut turns = record
        .sessions
        .iter()
        .position(|entry| entry.session == session)
        .map(|idx| record.sessions.remove(idx).turns)
        .unwrap_or_default();
    turns.push(account.to_owned());
    if turns.len() > MAX_TURNS {
        let cut = turns.len() - MAX_TURNS;
        turns.drain(..cut);
    }
    record.sessions.push(SessionLane {
        session: session.to_owned(),
        account: account.to_owned(),
        turns,
    });
    write_record(data_dir, &record)
}

pub fn drop_session_account(data_dir: &Path, session: &str) -> Result<(), LaneError> {
    if session.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    let mut record = read_record(data_dir);
    let before = record.sessions.len();
    record.sessions.retain(|entry| entry.session != session);
    if record.sessions.len() == before {
        return Ok(());
    }
    write_record(data_dir, &record)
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

fn unlink_if_symlink(link: &Path) -> LinkOutcome {
    match fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => match fs::remove_file(link) {
            Ok(()) => LinkOutcome::Removed,
            Err(_) => LinkOutcome::Blocked(
                link.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
        },
        _ => LinkOutcome::Removed,
    }
}

fn ensure_link(target: &Path, link: &Path, name: &str) -> LinkOutcome {
    match fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if fs::read_link(link).is_ok_and(|dest| dest == target) {
                return LinkOutcome::Linked;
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

fn link_sessions(shared: &Path, private: &Path, same_org: bool) -> LinkOutcome {
    let link = private.join("sessions");
    if !same_org {
        let outcome = unlink_if_symlink(&link);
        if fs::symlink_metadata(&link).is_err() {
            let _ = ensure_private_dir(&link);
        }
        return outcome;
    }
    ensure_link(&shared.join("sessions"), &link, "sessions")
}

fn sync_shared_links(shared: &Path, private: &Path, same_org: bool) -> Vec<String> {
    let mut blocked = Vec::new();
    if let LinkOutcome::Blocked(name) = link_sessions(shared, private, same_org) {
        blocked.push(name);
    }
    for name in SHARED_EXTRAS {
        let link = private.join(name);
        let outcome = if same_org {
            ensure_link(&shared.join(name), &link, name)
        } else {
            unlink_if_symlink(&link)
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

    fn active_id(&self) -> Option<String> {
        if let Some(id) = lock(&self.inner).active.clone() {
            return Some(id);
        }
        let bytes = fs::read(auth_path(&self.paths.home)).ok()?;
        login::identity(&bytes).map(|who| who.id)
    }

    fn same_organization(&self, first_id: &str, second_id: &str) -> bool {
        let orgs = Organizations::new(&self.paths.data_dir);
        if orgs.view().is_closed() {
            return false;
        }
        let first = orgs.resolve(Kind::Codex, first_id);
        let second = orgs.resolve(Kind::Codex, second_id);
        first.known && second.known && first.id == second.id
    }

    pub fn begin_turn(&self, id: &str, account: &str) -> Result<LaneStart, LaneError> {
        self.begin_turn_mode(id, account, cfg!(unix))
    }

    pub(in crate::accounts::codex) fn begin_turn_mode(
        &self,
        id: &str,
        account: &str,
        links_supported: bool,
    ) -> Result<LaneStart, LaneError> {
        if id.is_empty() || account.is_empty() {
            return Err(LaneError::InvalidInput);
        }
        let _op = lock(&self.op);
        let active = self.active_id();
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
        let dir = delegate::home(&self.paths.state_dir, account).ok_or(LaneError::InvalidInput)?;
        let active_id = active.ok_or(LaneError::Unavailable)?;
        let same_org = self.same_organization(&active_id, id);

        let existing = lock(&self.lanes).get(id).map(|lane| lane.dir.clone());
        if let Some(active_dir) = existing {
            if active_dir != dir {
                return Err(LaneError::Busy);
            }
            check_auth_private(&dir)?;
            copy_lane_settings(&self.paths.home, &dir)?;
            let blocked = sync_shared_links(&self.paths.home, &dir, same_org);
            let mut lanes = lock(&self.lanes);
            let Some(lane) = lanes.get_mut(id) else {
                return Err(LaneError::Unavailable);
            };
            lane.count += 1;
            lane.blocked.clone_from(&blocked);
            lane.shared_sessions = same_org;
            return Ok(LaneStart::Private(LaneLease {
                id: id.to_owned(),
                account: account.to_owned(),
                dir,
                blocked,
                shared_sessions: same_org,
            }));
        }

        check_auth_private(&dir)?;
        let gate = try_gate(&dir, Tool::Codex, true).map_err(|e| match e {
            fs::TryLockError::WouldBlock => LaneError::Busy,
            fs::TryLockError::Error(_) => LaneError::Lock,
        })?;
        if !self.deps.procs.reads_env() {
            return Err(LaneError::Unsupported);
        }
        copy_lane_settings(&self.paths.home, &dir)?;
        let run_nonce = next_nonce();
        self.prepare_seat_locked(id, &dir, &run_nonce, true)?;
        let blocked = sync_shared_links(&self.paths.home, &dir, same_org);
        lock(&self.lanes).insert(
            id.to_owned(),
            ActiveLane {
                _gate: gate,
                dir: dir.clone(),
                nonce: run_nonce,
                count: 1,
                blocked: blocked.clone(),
                shared_sessions: same_org,
            },
        );
        Ok(LaneStart::Private(LaneLease {
            id: id.to_owned(),
            account: account.to_owned(),
            dir,
            blocked,
            shared_sessions: same_org,
        }))
    }

    pub fn end_turn(&self, lease: LaneLease) -> Result<LaneEnded, LaneError> {
        let _op = lock(&self.op);
        let active = {
            let mut lanes = lock(&self.lanes);
            let matches_dir = lanes
                .get(&lease.id)
                .is_some_and(|lane| lane.dir == lease.dir);
            if !matches_dir {
                return Err(LaneError::Unavailable);
            }
            let remaining = match lanes.get_mut(&lease.id) {
                Some(lane) if lane.count > 1 => {
                    lane.count -= 1;
                    Some(lane.count)
                }
                _ => None,
            };
            if let Some(remaining) = remaining {
                return Ok(LaneEnded::StillInUse { remaining });
            }
            match lanes.remove(&lease.id) {
                Some(lane) => lane,
                None => return Err(LaneError::Unavailable),
            }
        };
        let (_saved, renewed) =
            self.finish_seat_locked(&lease.id, &lease.dir, &active.nonce, true)?;
        Ok(LaneEnded::Cleaned { renewed })
    }
}
