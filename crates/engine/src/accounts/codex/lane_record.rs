use super::lane::LaneError;
use crate::store::{self, DocChange};
use crate::tools::codex::list::rollout_session;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

pub const RECORD_DOC: &str = "accounts/codex-lanes";
pub const DAMAGED_DOC: &str = "accounts/codex-lanes-damaged";
pub const RECORD_VERSION: u32 = 1;
pub const MAX_TURNS: usize = 32;
pub const MAX_SESSIONS: usize = 512;

static SEEN: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Mutex::default);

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenLane {
    pub readable: SessionLane,
    raw: Value,
}

impl BrokenLane {
    fn of(raw: Value) -> BrokenLane {
        let text = |key: &str| raw.get(key).and_then(Value::as_str).map(str::to_owned);
        BrokenLane {
            readable: SessionLane {
                session: text("session").unwrap_or_default(),
                account: text("account").unwrap_or_default(),
                organization: text("organization"),
                ..SessionLane::default()
            },
            raw,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recorded {
    Nothing,
    Lane(SessionLane),
    Broken(SessionLane),
    Damaged,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneRecord {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub sessions: Vec<SessionLane>,
    #[serde(skip)]
    pub broken: Vec<BrokenLane>,
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

fn empty_record() -> LaneRecord {
    LaneRecord {
        version: RECORD_VERSION,
        ..LaneRecord::default()
    }
}

fn seen_revisions() -> MutexGuard<'static, HashMap<PathBuf, u64>> {
    SEEN.lock().unwrap_or_else(|e| e.into_inner())
}

fn seen_revision(data_dir: &Path) -> u64 {
    seen_revisions().get(data_dir).copied().unwrap_or(0)
}

pub(super) fn note_revision(data_dir: &Path, revision: u64) {
    let mut seen = seen_revisions();
    match seen.get_mut(data_dir) {
        Some(last) => *last = revision.max(*last),
        None => {
            seen.insert(data_dir.to_path_buf(), revision);
        }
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

pub(super) enum ParseError {
    Damaged,
    NewerVersion,
}

fn parse_doc(text: &str) -> Result<LaneRecord, ParseError> {
    let mut fields: Map<String, Value> =
        serde_json::from_str(text).map_err(|_| ParseError::Damaged)?;
    let newer = |v: u64| v != 0 && v != u64::from(RECORD_VERSION);
    if fields
        .get("version")
        .and_then(Value::as_u64)
        .is_some_and(newer)
    {
        return Err(ParseError::NewerVersion);
    }
    let listed = fields.remove("sessions");
    let mut record: LaneRecord =
        serde_json::from_value(Value::Object(fields)).map_err(|_| ParseError::Damaged)?;
    let listed = match listed {
        None => Vec::new(),
        Some(Value::Array(listed)) => listed,
        Some(_) => return Err(ParseError::Damaged),
    };
    for raw in listed {
        match SessionLane::deserialize(&raw) {
            Ok(lane) if lane.session.is_empty() || !lane.account.is_empty() => {
                record.sessions.push(lane);
            }
            _ => record.broken.push(BrokenLane::of(raw)),
        }
    }
    Ok(bound_record(record))
}

fn encode_doc(record: LaneRecord) -> serde_json::Result<String> {
    let bounded = bound_record(record);
    let mut fields = serde_json::to_value(&bounded)?;
    if let Some(listed) = fields.get_mut("sessions").and_then(Value::as_array_mut) {
        listed.extend(bounded.broken.into_iter().map(|broken| broken.raw));
    }
    serde_json::to_string(&fields)
}

pub fn read_record(data_dir: &Path) -> LaneRecord {
    let Ok(Some(text)) = store::doc(data_dir, RECORD_DOC) else {
        return empty_record();
    };
    let record = parse_doc(&text).unwrap_or_else(|_| empty_record());
    note_revision(data_dir, record.revision);
    record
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
        let broken = record.broken.len();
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
        record.revision = next_revision(record.revision.max(seen_revision(data_dir)));
        revision.set(record.revision);
        let repaired = record.broken.len() < broken;
        let encoded = encode_doc(record).map_err(|_| {
            cause.set(Some(LaneError::Files));
            "lane record encode failed".to_owned()
        })?;
        let backup = match damaged.or_else(|| docs[0].clone().filter(|_| repaired)) {
            Some(raw) => DocChange::Set(raw),
            None => DocChange::Keep,
        };
        Ok(vec![DocChange::Set(encoded), backup])
    });
    match result {
        Ok(()) => {
            note_revision(data_dir, revision.get());
            Ok(revision.get())
        }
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

pub(super) fn existing_session_ids(
    shared_sessions: &Path,
    lane_homes: &[PathBuf],
) -> Option<HashSet<String>> {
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
    let named = |entry: &SessionLane| entry.session == session;
    if record.sessions.iter().any(named) || record.broken.iter().any(|b| named(&b.readable)) {
        return Ok(());
    }
    if record.sessions.len() + record.broken.len() < MAX_SESSIONS {
        return Ok(());
    }
    if let Some(ids) = existing {
        record.sessions.retain(|entry| ids.contains(&entry.session));
        record
            .broken
            .retain(|broken| ids.contains(&broken.readable.session));
    }
    if record.sessions.len() + record.broken.len() >= MAX_SESSIONS {
        return Err(LaneError::Full);
    }
    Ok(())
}

pub fn session_account(data_dir: &Path, session: &str) -> Result<Option<String>, LaneError> {
    Ok(session_lane(data_dir, session)?.map(|entry| entry.account))
}

pub fn session_lane(data_dir: &Path, session: &str) -> Result<Option<SessionLane>, LaneError> {
    match session_record(data_dir, session)? {
        Recorded::Nothing => Ok(None),
        Recorded::Lane(lane) => Ok(Some(lane)),
        Recorded::Broken(_) | Recorded::Damaged => Err(LaneError::Files),
    }
}

pub fn session_record(data_dir: &Path, session: &str) -> Result<Recorded, LaneError> {
    if session.is_empty() {
        return Ok(Recorded::Nothing);
    }
    let Some(text) = store::doc(data_dir, RECORD_DOC).map_err(|_| LaneError::StoreBusy)? else {
        return Ok(Recorded::Nothing);
    };
    let record = match parse_doc(&text) {
        Ok(record) => record,
        Err(ParseError::Damaged) => return Ok(Recorded::Damaged),
        Err(ParseError::NewerVersion) => return Err(LaneError::Files),
    };
    let named = |entry: &SessionLane| entry.session == session;
    let mut broken = record.broken.into_iter().map(|broken| broken.readable);
    if let Some(entry) = broken.find(named) {
        return Ok(Recorded::Broken(entry));
    }
    let lane = record.sessions.into_iter().find(named);
    Ok(lane.map_or(Recorded::Nothing, Recorded::Lane))
}

fn take_lane(record: &mut LaneRecord, session: &str, account: &str) -> SessionLane {
    record
        .broken
        .retain(|broken| broken.readable.session != session);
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

pub(super) fn apply_session_account(
    data_dir: &Path,
    raw_doc: Option<&str>,
    session: &str,
    account: &str,
    organization: Option<&str>,
    existing: Option<&HashSet<String>>,
) -> Result<(DocChange, DocChange, u64), LaneError> {
    let (mut record, damaged) = match raw_doc {
        None => (empty_record(), None),
        Some(text) => match parse_doc(text) {
            Ok(record) => (record, None),
            Err(ParseError::Damaged) => (empty_record(), Some(text.to_owned())),
            Err(ParseError::NewerVersion) => return Err(LaneError::Files),
        },
    };
    let broken = record.broken.len();
    ensure_capacity(&mut record, session, existing)?;
    let mut entry = take_lane(&mut record, session, account);
    if let Some(organization) = organization {
        entry.organization = Some(organization.to_owned());
    }
    record.sessions.push(entry);
    record.revision = next_revision(record.revision.max(seen_revision(data_dir)));
    let revision = record.revision;
    let repaired = record.broken.len() < broken;
    let encoded = encode_doc(record).map_err(|_| LaneError::Files)?;
    let backup = match damaged.or_else(|| raw_doc.map(str::to_owned).filter(|_| repaired)) {
        Some(raw) => DocChange::Set(raw),
        None => DocChange::Keep,
    };
    Ok((DocChange::Set(encoded), backup, revision))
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

fn drop_lane(record: &mut LaneRecord, session: &str) -> bool {
    let before = record.sessions.len() + record.broken.len();
    record.sessions.retain(|entry| entry.session != session);
    record
        .broken
        .retain(|broken| broken.readable.session != session);
    record.sessions.len() + record.broken.len() != before
}

pub fn drop_session_account(data_dir: &Path, session: &str) -> Result<u64, LaneError> {
    if session.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    edit_record(data_dir, |record| {
        let behind = record.revision < seen_revision(data_dir).max(1);
        Ok(drop_lane(record, session) || behind)
    })
}

pub fn forget_session(data_dir: &Path, session: &str) -> Result<(), LaneError> {
    if session.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    if matches!(store::doc(data_dir, RECORD_DOC), Ok(None)) {
        return Ok(());
    }
    edit_record(data_dir, |record| Ok(drop_lane(record, session))).map(drop)
}
