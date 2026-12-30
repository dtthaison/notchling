use super::lane::LaneError;
use super::lane_record::{
    apply_session_account, existing_session_ids, note_revision, session_account, ParseError,
    DAMAGED_DOC, RECORD_DOC,
};
use crate::store::{self, DocChange};
use crate::tools::codex::children::day_folders;
pub use crate::tools::codex::copies::real_sessions;
use crate::tools::codex::list::{find_rollout, rollout_session};
use crate::tools::codex::runs::ANNOUNCE_WAIT;
use crate::transcript::codex::lineage_of_payload;
use crate::transcript::util::{date_field, parse_object, str_of};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const PENDING_DOC: &str = "accounts/codex-pending-starts";
pub const PENDING_VERSION: u32 = 1;
pub const START_WINDOW: Duration = Duration::from_secs(ANNOUNCE_WAIT.as_secs() + 20);

const CLOCK_SLACK: f64 = 1.0;
const FIRST_LINE: u64 = 4 * 1_024 * 1_024;
const DAY_MS: i64 = 86_400_000;
const OPENED_BY_HAND: [&str; 2] = ["cli", "vscode"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingStart {
    pub id: String,
    pub account: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    pub folder: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane_home: Option<String>,
    pub started_secs: u64,
    pub started_nanos: u32,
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

fn drop_pending(data_dir: &Path, gone: impl Fn(&PendingStart) -> bool) -> Result<(), LaneError> {
    if matches!(store::doc(data_dir, PENDING_DOC), Ok(None)) {
        return Ok(());
    }
    edit_pending(data_dir, |list| {
        let before = list.pending.len();
        list.pending.retain(|item| !gone(item));
        list.pending.len() != before
    })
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
    drop_pending(data_dir, |item| item.id == pending_id)
}

pub fn clear_pending_session(data_dir: &Path, session: &str) -> Result<(), LaneError> {
    if session.is_empty() {
        return Ok(());
    }
    drop_pending(data_dir, |item| item.session.as_deref() == Some(session))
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

fn same_folder(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

struct Birth {
    created: f64,
    folder: String,
    ours: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Made {
    Perhaps,
    Unknown,
    Elsewhere,
}

fn since_epoch(time: SystemTime) -> Option<f64> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_secs_f64())
}

fn file_made(rollout: &Path) -> Option<f64> {
    let meta = fs::metadata(rollout).ok()?;
    since_epoch(meta.created().or_else(|_| meta.modified()).ok()?)
}

fn birth_of(rollout: &Path) -> Option<Birth> {
    let file = fs::File::open(rollout).ok()?;
    let mut line = Vec::new();
    BufReader::new(file.take(FIRST_LINE))
        .read_until(b'\n', &mut line)
        .ok()?;
    let first = Value::Object(parse_object(&line)?);
    let payload = first.get("payload")?;
    let by_hand = str_of(payload, "source").is_some_and(|how| OPENED_BY_HAND.contains(&how));
    Some(Birth {
        created: date_field(&first).or_else(|| file_made(rollout))?,
        folder: str_of(payload, "cwd")?.to_owned(),
        ours: !by_hand && lineage_of_payload(payload).is_none(),
    })
}

pub struct StartPlaces<'a> {
    pub data_dir: &'a Path,
    pub shared_sessions: &'a Path,
    pub lane_homes: &'a [PathBuf],
    pub running: &'a HashSet<String>,
    pub unpinned: &'a HashSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartBlock {
    Free,
    Starting,
    Unrecorded,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settled {
    pub recorded: Vec<String>,
    pub waiting: bool,
}

fn lane_holding<'a>(lane_homes: &'a [PathBuf], session: &str) -> Option<&'a Path> {
    let holds = |home: &&PathBuf| {
        real_sessions(home).is_some_and(|dir| find_rollout(&dir, session).is_some())
    };
    lane_homes.iter().find(holds).map(PathBuf::as_path)
}

impl PendingStart {
    fn started(&self) -> f64 {
        self.started_secs as f64 + f64::from(self.started_nanos) / 1e9
    }

    fn window_ends(&self) -> f64 {
        self.started() + START_WINDOW.as_secs_f64() + CLOCK_SLACK
    }

    fn window_over(&self) -> bool {
        now_stamp().0 as f64 > self.window_ends()
    }

    fn made(&self, rollout: &Path) -> Made {
        let window = self.started() - CLOCK_SLACK..=self.window_ends();
        let (likely, answer) = match birth_of(rollout) {
            Some(birth) => (
                birth.ours
                    && window.contains(&birth.created)
                    && same_folder(&birth.folder, &self.folder),
                Made::Perhaps,
            ),
            None => (
                file_made(rollout).is_none_or(|at| window.contains(&at)),
                Made::Unknown,
            ),
        };
        if likely {
            answer
        } else {
            Made::Elsewhere
        }
    }

    fn sessions_dir(&self, shared_sessions: &Path) -> Option<PathBuf> {
        match self.lane_home.as_deref() {
            Some(home) => real_sessions(Path::new(home)),
            None => Some(shared_sessions.to_path_buf()),
        }
    }

    fn unclaimed(&self, places: &StartPlaces) -> Result<(Vec<String>, bool), LaneError> {
        let Some(sessions) = self.sessions_dir(places.shared_sessions) else {
            return Ok((Vec::new(), false));
        };
        let next_day = (self.started() * 1000.0) as i64 + DAY_MS;
        let (mut found, mut unknown) = (Vec::new(), false);
        for day in day_folders(&sessions, next_day, 3) {
            for file in fs::read_dir(day).into_iter().flatten().flatten() {
                let name = file.file_name();
                let Some(session) = name.to_str().and_then(rollout_session) else {
                    continue;
                };
                if places.unpinned.contains(session) {
                    continue;
                }
                let made = self.made(&file.path());
                if made == Made::Elsewhere || session_account(places.data_dir, session)?.is_some() {
                    continue;
                }
                match made {
                    Made::Perhaps => found.push(session.to_owned()),
                    _ => unknown = true,
                }
            }
        }
        found.sort();
        Ok((found, unknown))
    }
}

fn pending_list(data_dir: &Path) -> Result<Option<Vec<PendingStart>>, LaneError> {
    match store::doc(data_dir, PENDING_DOC).map_err(|_| LaneError::StoreBusy)? {
        None => Ok(Some(Vec::new())),
        Some(text) => Ok(parse_pending(&text).ok().map(|list| list.pending)),
    }
}

pub fn pending_blocks_session(
    places: &StartPlaces,
    session: &str,
) -> Result<StartBlock, LaneError> {
    if session.is_empty() {
        return Ok(StartBlock::Free);
    }
    let Some(pending) = pending_list(places.data_dir)? else {
        return Ok(StartBlock::Unrecorded);
    };
    let named = |entry: &PendingStart| entry.session.as_deref() == Some(session);
    if pending.iter().any(named) {
        return Ok(StartBlock::Unrecorded);
    }
    let nothing_to_look_at = pending.is_empty() && places.lane_homes.is_empty();
    if nothing_to_look_at || places.unpinned.contains(session) {
        return Ok(StartBlock::Free);
    }
    let running = |entry: &PendingStart| places.running.contains(&entry.id);
    let mut unnamed = pending.iter().filter(|entry| entry.session.is_none());
    if let Some(rollout) = find_rollout(places.shared_sessions, session) {
        let mut likely = unnamed
            .filter(|entry| entry.lane_home.is_none() && entry.made(&rollout) != Made::Elsewhere)
            .peekable();
        return Ok(if likely.peek().is_none() {
            StartBlock::Free
        } else if likely.all(running) {
            StartBlock::Starting
        } else {
            StartBlock::Unrecorded
        });
    }
    let Some(home) = lane_holding(places.lane_homes, session) else {
        return Ok(StartBlock::Free);
    };
    let of_this_lane =
        |entry: &PendingStart| entry.lane_home.as_deref().map(Path::new) == Some(home);
    Ok(
        if unnamed.any(|entry| of_this_lane(entry) && running(entry)) {
            StartBlock::Starting
        } else {
            StartBlock::Unrecorded
        },
    )
}

pub fn settle_pending_starts(places: &StartPlaces, ended: Option<&str>) -> Settled {
    let mut settled = Settled::default();
    let pending = match pending_list(places.data_dir) {
        Ok(pending) => pending.unwrap_or_default(),
        Err(_) => {
            settled.waiting = true;
            return settled;
        }
    };
    for entry in &pending {
        let due = match ended {
            Some(id) => entry.id == id,
            None => !places.running.contains(&entry.id),
        };
        if !due {
            continue;
        }
        match settle_one(places, entry, ended.is_some(), &mut settled.recorded) {
            Ok(waiting) => settled.waiting |= waiting,
            Err(LaneError::StoreBusy) => settled.waiting = true,
            Err(_) => {}
        }
    }
    settled
}

fn settle_one(
    places: &StartPlaces,
    entry: &PendingStart,
    ended: bool,
    recorded: &mut Vec<String>,
) -> Result<bool, LaneError> {
    let (found, unknown) = match entry.session.as_deref() {
        Some(named) => {
            if session_account(places.data_dir, named)?.is_some() {
                clear_pending_start(places.data_dir, &entry.id)?;
                return Ok(false);
            }
            let there = find_rollout(places.shared_sessions, named).is_some()
                || lane_holding(places.lane_homes, named).is_some();
            (Vec::from_iter(there.then(|| named.to_owned())), false)
        }
        None => entry.unclaimed(places)?,
    };
    if found.is_empty() && unknown {
        return Ok(!entry.window_over());
    }
    if found.is_empty() {
        if ended || entry.window_over() {
            clear_pending_start(places.data_dir, &entry.id)?;
            return Ok(false);
        }
        return Ok(true);
    }
    let own_lane = entry.lane_home.is_some();
    let unsure = unknown || found.len() > 1;
    if entry.session.is_none() && !own_lane && unsure {
        return Ok(false);
    }
    for session in found {
        complete_pending_start(
            places.data_dir,
            places.shared_sessions,
            places.lane_homes,
            &entry.id,
            &session,
            &entry.account,
            entry.organization.as_deref(),
        )?;
        recorded.push(session);
    }
    Ok(false)
}

#[cfg(test)]
#[path = "lane_pending_tests.rs"]
mod tests;
