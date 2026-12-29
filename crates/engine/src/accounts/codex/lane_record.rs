use super::lane::LaneError;
use crate::store::{self, DocChange};
use crate::tools::codex::list::rollout_session;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::cell::Cell;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const RECORD_DOC: &str = "accounts/codex-lanes";
pub const DAMAGED_DOC: &str = "accounts/codex-lanes-damaged";
pub const RECORD_VERSION: u32 = 1;
pub const MAX_TURNS: usize = 32;
pub const MAX_SESSIONS: usize = 512;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionLane {
    pub session: String,
    pub account: String,
    #[serde(default)]
    pub turns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneRecord {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub sessions: Vec<SessionLane>,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

fn empty_record() -> LaneRecord {
    LaneRecord {
        version: RECORD_VERSION,
        ..LaneRecord::default()
    }
}

fn next_revision(last: u64) -> u64 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64);
    now.max(last.saturating_add(1))
}

pub fn bound_record(mut record: LaneRecord) -> LaneRecord {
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
    record
}

enum ParseError {
    Damaged,
    NewerVersion,
}

fn parse_doc(text: &str) -> Result<LaneRecord, ParseError> {
    let record: LaneRecord = serde_json::from_str(text).map_err(|_| ParseError::Damaged)?;
    if record.version != 0 && record.version != RECORD_VERSION {
        return Err(ParseError::NewerVersion);
    }
    Ok(bound_record(record))
}

pub fn read_record(data_dir: &Path) -> LaneRecord {
    let Ok(Some(text)) = store::doc(data_dir, RECORD_DOC) else {
        return empty_record();
    };
    parse_doc(&text).unwrap_or_else(|_| empty_record())
}

fn edit_record(
    data_dir: &Path,
    change: impl FnOnce(&mut LaneRecord) -> Result<bool, LaneError>,
) -> Result<u64, LaneError> {
    let cause = Cell::new(None);
    let revision = Cell::new(0);
    let result = store::update_docs(data_dir, &[RECORD_DOC, DAMAGED_DOC], |docs| {
        let (mut record, damaged) = match docs[0].as_deref() {
            None => (empty_record(), None),
            Some(text) => match parse_doc(text) {
                Ok(record) => (record, None),
                Err(ParseError::Damaged) => (empty_record(), Some(text.to_owned())),
                Err(ParseError::NewerVersion) => {
                    cause.set(Some(LaneError::Files));
                    return Err("unsupported lane record version".to_owned());
                }
            },
        };
        let changed = match change(&mut record) {
            Ok(changed) => changed,
            Err(err) => {
                cause.set(Some(err));
                return Err(err.to_string());
            }
        };
        if !changed && damaged.is_none() {
            revision.set(record.revision);
            return Ok(vec![DocChange::Keep, DocChange::Keep]);
        }
        record.revision = next_revision(record.revision);
        revision.set(record.revision);
        let bounded = bound_record(record);
        let encoded = serde_json::to_string(&bounded).map_err(|_| {
            cause.set(Some(LaneError::Files));
            "lane record encode failed".to_owned()
        })?;
        let backup = match damaged {
            Some(raw) => DocChange::Set(raw),
            None => DocChange::Keep,
        };
        Ok(vec![DocChange::Set(encoded), backup])
    });
    match result {
        Ok(()) => Ok(revision.get()),
        Err(_) => Err(cause.get().unwrap_or(LaneError::StoreBusy)),
    }
}

fn listed(dir: &Path) -> std::io::Result<Vec<fs::DirEntry>> {
    match fs::read_dir(dir) {
        Ok(entries) => entries.collect(),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(Vec::new())
        }
        Err(e) => Err(e),
    }
}

fn collect_ids(sessions_dir: &Path, ids: &mut HashSet<String>) -> std::io::Result<()> {
    for year in listed(sessions_dir)? {
        for month in listed(&year.path())? {
            for day in listed(&month.path())? {
                for entry in listed(&day.path())? {
                    if let Some(id) = entry.file_name().to_str().and_then(rollout_session) {
                        ids.insert(id.to_owned());
                    }
                }
            }
        }
    }
    Ok(())
}

fn existing_session_ids(shared_sessions: &Path, lane_homes: &[PathBuf]) -> Option<HashSet<String>> {
    if !shared_sessions.is_dir() {
        return None;
    }
    let mut ids = HashSet::new();
    collect_ids(shared_sessions, &mut ids).ok()?;
    for lane_home in lane_homes {
        let lane_sessions = lane_home.join("sessions");
        if fs::symlink_metadata(&lane_sessions)
            .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_dir())
        {
            collect_ids(&lane_sessions, &mut ids).ok()?;
        }
    }
    Some(ids)
}

fn ensure_capacity(
    record: &mut LaneRecord,
    session: &str,
    existing: Option<&HashSet<String>>,
) -> Result<(), LaneError> {
    if record.sessions.iter().any(|entry| entry.session == session) {
        return Ok(());
    }
    if record.sessions.len() < MAX_SESSIONS {
        return Ok(());
    }
    if let Some(ids) = existing {
        record.sessions.retain(|entry| ids.contains(&entry.session));
    }
    if record.sessions.len() >= MAX_SESSIONS {
        return Err(LaneError::Full);
    }
    Ok(())
}

pub fn session_account(data_dir: &Path, session: &str) -> Result<Option<String>, LaneError> {
    Ok(session_lane(data_dir, session)?.map(|entry| entry.account))
}

pub fn session_lane(data_dir: &Path, session: &str) -> Result<Option<SessionLane>, LaneError> {
    if session.is_empty() {
        return Ok(None);
    }
    let Some(text) = store::doc(data_dir, RECORD_DOC).map_err(|_| LaneError::StoreBusy)? else {
        return Ok(None);
    };
    let record = parse_doc(&text).map_err(|_| LaneError::Files)?;
    Ok(record
        .sessions
        .into_iter()
        .find(|entry| entry.session == session))
}

fn take_lane(record: &mut LaneRecord, session: &str, account: &str) -> SessionLane {
    let mut entry = record
        .sessions
        .iter()
        .position(|entry| entry.session == session)
        .map(|idx| record.sessions.remove(idx))
        .unwrap_or_default();
    if entry.account != account {
        entry.organization = None;
    }
    entry.session = session.to_owned();
    entry.account = account.to_owned();
    entry
}

pub fn set_session_account(
    data_dir: &Path,
    session: &str,
    account: &str,
) -> Result<u64, LaneError> {
    set_session_account_inner(data_dir, session, account, None, None)
}

pub fn set_session_account_pruning(
    data_dir: &Path,
    shared_sessions: &Path,
    lane_homes: &[PathBuf],
    session: &str,
    account: &str,
    organization: Option<&str>,
) -> Result<u64, LaneError> {
    let existing = existing_session_ids(shared_sessions, lane_homes);
    set_session_account_inner(data_dir, session, account, organization, existing.as_ref())
}

fn set_session_account_inner(
    data_dir: &Path,
    session: &str,
    account: &str,
    organization: Option<&str>,
    existing: Option<&HashSet<String>>,
) -> Result<u64, LaneError> {
    if session.is_empty() || account.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    edit_record(data_dir, |record| {
        ensure_capacity(record, session, existing)?;
        let mut entry = take_lane(record, session, account);
        if let Some(organization) = organization {
            entry.organization = Some(organization.to_owned());
        }
        record.sessions.push(entry);
        Ok(true)
    })
}

pub fn record_turn(data_dir: &Path, session: &str, account: &str) -> Result<(), LaneError> {
    record_turn_inner(data_dir, session, account, None)
}

pub fn record_turn_pruning(
    data_dir: &Path,
    shared_sessions: &Path,
    lane_homes: &[PathBuf],
    session: &str,
    account: &str,
) -> Result<(), LaneError> {
    let existing = existing_session_ids(shared_sessions, lane_homes);
    record_turn_inner(data_dir, session, account, existing.as_ref())
}

fn record_turn_inner(
    data_dir: &Path,
    session: &str,
    account: &str,
    existing: Option<&HashSet<String>>,
) -> Result<(), LaneError> {
    if session.is_empty() || account.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    edit_record(data_dir, |record| {
        ensure_capacity(record, session, existing)?;
        let mut entry = take_lane(record, session, account);
        entry.turns.push(account.to_owned());
        if entry.turns.len() > MAX_TURNS {
            let cut = entry.turns.len() - MAX_TURNS;
            entry.turns.drain(..cut);
        }
        record.sessions.push(entry);
        Ok(true)
    })
    .map(drop)
}

pub fn drop_session_account(data_dir: &Path, session: &str) -> Result<u64, LaneError> {
    if session.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    if matches!(store::doc(data_dir, RECORD_DOC), Ok(None)) {
        return Ok(0);
    }
    edit_record(data_dir, |record| {
        let before = record.sessions.len();
        record.sessions.retain(|entry| entry.session != session);
        Ok(record.sessions.len() != before)
    })
}
