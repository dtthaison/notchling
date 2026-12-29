use super::lane::LaneError;
use super::lane_record::{
    apply_session_account, existing_session_ids, note_revision, ParseError, DAMAGED_DOC, RECORD_DOC,
};
use crate::store::{self, DocChange};
use crate::tools::codex::list::find_rollout;
use crate::transcript::codex::meta;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PENDING_DOC: &str = "accounts/codex-pending-starts";
pub const PENDING_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingStart {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    pub folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane_home: Option<String>,
    pub started_secs: u64,
    pub started_nanos: u32,
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingStarts {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub pending: Vec<PendingStart>,
}

pub fn now_stamp() -> (u64, u32) {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    (since.as_secs(), since.subsec_nanos())
}

fn empty_pending() -> PendingStarts {
    PendingStarts {
        version: PENDING_VERSION,
        pending: Vec::new(),
    }
}

fn parse_pending(text: &str) -> Result<PendingStarts, ParseError> {
    let parsed: PendingStarts = serde_json::from_str(text).map_err(|_| ParseError::Damaged)?;
    if parsed.version != 0 && parsed.version != PENDING_VERSION {
        return Err(ParseError::NewerVersion);
    }
    Ok(parsed)
}

fn encode_pending(mut pending: PendingStarts) -> Result<String, String> {
    pending.version = PENDING_VERSION;
    serde_json::to_string(&pending).map_err(|_| "pending starts encode failed".to_owned())
}

fn edit_pending(
    data_dir: &Path,
    change: impl FnOnce(&mut PendingStarts) -> bool,
) -> Result<(), LaneError> {
    let result = store::update_docs(data_dir, &[PENDING_DOC], |docs| {
        let mut list = match docs[0].as_deref() {
            None => empty_pending(),
            Some(text) => parse_pending(text).map_err(|_| "damaged pending starts".to_owned())?,
        };
        if !change(&mut list) {
            return Ok(vec![DocChange::Keep]);
        }
        Ok(vec![DocChange::Set(encode_pending(list)?)])
    });
    result.map_err(|_| LaneError::StoreBusy)
}

pub fn record_pending_start(data_dir: &Path, entry: PendingStart) -> Result<(), LaneError> {
    if entry.id.is_empty() || entry.account.is_empty() || entry.folder.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    edit_pending(data_dir, |list| {
        list.pending.retain(|item| item.id != entry.id);
        list.pending.push(entry);
        true
    })
}

pub fn clear_pending_start(data_dir: &Path, pending_id: &str) -> Result<(), LaneError> {
    if pending_id.is_empty() {
        return Ok(());
    }
    if matches!(store::doc(data_dir, PENDING_DOC), Ok(None)) {
        return Ok(());
    }
    edit_pending(data_dir, |list| {
        let before = list.pending.len();
        list.pending.retain(|item| item.id != pending_id);
        list.pending.len() != before
    })
}

pub fn mark_pending_start_failed(
    data_dir: &Path,
    pending_id: &str,
    session: Option<&str>,
) -> Result<(), LaneError> {
    if pending_id.is_empty() {
        return Ok(());
    }
    edit_pending(data_dir, |list| {
        let Some(item) = list.pending.iter_mut().find(|item| item.id == pending_id) else {
            return false;
        };
        if let Some(session) = session.filter(|s| !s.is_empty()) {
            item.session = Some(session.to_owned());
            return true;
        }
        false
    })
}

#[allow(clippy::too_many_arguments)]
pub fn complete_pending_start(
    data_dir: &Path,
    shared_sessions: &Path,
    lane_homes: &[PathBuf],
    pending_id: &str,
    session: &str,
    account: &str,
    organization: Option<&str>,
) -> Result<u64, LaneError> {
    if session.is_empty() || account.is_empty() {
        return Err(LaneError::InvalidInput);
    }
    let existing = existing_session_ids(shared_sessions, lane_homes);
    let cause = std::cell::Cell::new(None);
    let revision = std::cell::Cell::new(0);
    let result = store::update_docs(data_dir, &[RECORD_DOC, DAMAGED_DOC, PENDING_DOC], |docs| {
        let (record_change, backup, rev) = apply_session_account(
            data_dir,
            docs[0].as_deref(),
            session,
            account,
            organization,
            existing.as_ref(),
        )
        .map_err(|err| {
            cause.set(Some(err));
            err.to_string()
        })?;
        revision.set(rev);
        let pending_change = match docs[2].as_deref() {
            None => DocChange::Keep,
            Some(text) => {
                let mut list = parse_pending(text).map_err(|_| {
                    cause.set(Some(LaneError::Files));
                    "damaged pending starts".to_owned()
                })?;
                let before = list.pending.len();
                list.pending.retain(|item| item.id != pending_id);
                if list.pending.len() != before {
                    DocChange::Set(encode_pending(list)?)
                } else {
                    DocChange::Keep
                }
            }
        };
        Ok(vec![record_change, backup, pending_change])
    });
    match result {
        Ok(()) => {
            note_revision(data_dir, revision.get());
            Ok(revision.get())
        }
        Err(_) => Err(cause.get().unwrap_or(LaneError::StoreBusy)),
    }
}

fn modified_stamp(path: &Path) -> Option<(u64, u32)> {
    let since = fs::metadata(path)
        .ok()?
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?;
    Some((since.as_secs(), since.subsec_nanos()))
}

fn same_folder(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

fn rollout_matches_pending(shared_sessions: &Path, entry: &PendingStart, session: &str) -> bool {
    if let Some(lane_home) = entry.lane_home.as_deref() {
        let lane_sessions = Path::new(lane_home).join("sessions");
        if fs::symlink_metadata(&lane_sessions)
            .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_dir())
            && find_rollout(&lane_sessions, session).is_some()
        {
            return true;
        }
    }
    let Some(rollout) = find_rollout(shared_sessions, session) else {
        return false;
    };
    let Some(stamp) = modified_stamp(&rollout) else {
        return false;
    };
    if stamp < (entry.started_secs, entry.started_nanos) {
        return false;
    }
    meta(&rollout.to_string_lossy()).is_some_and(|told| same_folder(&told.cwd, &entry.folder))
}

pub fn pending_blocks_session(
    data_dir: &Path,
    session: &str,
    shared_sessions: &Path,
    lane_homes: &[PathBuf],
) -> Result<bool, LaneError> {
    if session.is_empty() {
        return Ok(false);
    }
    let Some(text) = store::doc(data_dir, PENDING_DOC).map_err(|_| LaneError::StoreBusy)? else {
        return Ok(false);
    };
    let list = match parse_pending(&text) {
        Ok(list) => list,
        Err(_) => return Ok(true),
    };
    if list.pending.is_empty() {
        return Ok(false);
    }
    for entry in &list.pending {
        if entry.session.as_deref() == Some(session) {
            return Ok(true);
        }
        if entry.session.is_none() && rollout_matches_pending(shared_sessions, entry, session) {
            return Ok(true);
        }
        if entry.session.is_none() {
            for lane_home in lane_homes {
                let sessions = lane_home.join("sessions");
                if fs::symlink_metadata(&sessions)
                    .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_dir())
                    && find_rollout(&sessions, session).is_some()
                {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}
