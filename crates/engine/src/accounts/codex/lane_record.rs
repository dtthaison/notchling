use super::lane::LaneError;
use crate::store::{self, DocChange};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const RECORD_DOC: &str = "accounts/codex-lanes";
pub const DAMAGED_DOC: &str = "accounts/codex-lanes-damaged";
pub const RECORD_VERSION: u32 = 1;
pub const MAX_TURNS: usize = 32;
pub const MAX_SESSIONS: usize = 512;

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

fn empty_record() -> LaneRecord {
    LaneRecord {
        version: RECORD_VERSION,
        sessions: Vec::new(),
    }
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
    if record.sessions.len() > MAX_SESSIONS {
        let cut = record.sessions.len() - MAX_SESSIONS;
        record.sessions.drain(..cut);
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
    change: impl FnOnce(&mut LaneRecord) -> bool,
) -> Result<(), LaneError> {
    store::update_docs(data_dir, &[RECORD_DOC, DAMAGED_DOC], |docs| {
        let (mut record, damaged) = match docs[0].as_deref() {
            None => (empty_record(), None),
            Some(text) => match parse_doc(text) {
                Ok(record) => (record, None),
                Err(ParseError::Damaged) => (empty_record(), Some(text.to_owned())),
                Err(ParseError::NewerVersion) => {
                    return Err("unsupported lane record version".to_owned());
                }
            },
        };
        let changed = change(&mut record);
        if !changed && damaged.is_none() {
            return Ok(vec![DocChange::Keep, DocChange::Keep]);
        }
        let bounded = bound_record(record);
        let encoded =
            serde_json::to_string(&bounded).map_err(|_| "lane record encode failed".to_owned())?;
        let backup = match damaged {
            Some(raw) => DocChange::Set(raw),
            None => DocChange::Keep,
        };
        Ok(vec![DocChange::Set(encoded), backup])
    })
    .map_err(|_| LaneError::Files)
}

pub fn session_account(data_dir: &Path, session: &str) -> Result<Option<String>, LaneError> {
    if session.is_empty() {
        return Ok(None);
    }
    let Some(text) = store::doc(data_dir, RECORD_DOC).map_err(|_| LaneError::Files)? else {
        return Ok(None);
    };
    let record = parse_doc(&text).map_err(|_| LaneError::Files)?;
    Ok(record
        .sessions
        .into_iter()
        .find(|entry| entry.session == session)
        .map(|entry| entry.account))
}

pub fn set_session_account(data_dir: &Path, session: &str, account: &str) -> Result<(), LaneError> {
    if session.is_empty() || account.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    edit_record(data_dir, |record| {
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
        true
    })
}

pub fn record_turn(data_dir: &Path, session: &str, account: &str) -> Result<(), LaneError> {
    if session.is_empty() || account.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    edit_record(data_dir, |record| {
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
        true
    })
}

pub fn drop_session_account(data_dir: &Path, session: &str) -> Result<(), LaneError> {
    if session.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    if matches!(store::doc(data_dir, RECORD_DOC), Ok(None)) {
        return Ok(());
    }
    edit_record(data_dir, |record| {
        let before = record.sessions.len();
        record.sessions.retain(|entry| entry.session != session);
        record.sessions.len() != before
    })
}

pub fn drop_account_sessions(data_dir: &Path, account: &str) -> Result<(), LaneError> {
    if account.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    if matches!(store::doc(data_dir, RECORD_DOC), Ok(None)) {
        return Ok(());
    }
    edit_record(data_dir, |record| {
        let before = record.sessions.len();
        record.sessions.retain(|entry| entry.account != account);
        record.sessions.len() != before
    })
}
