use super::lanes::{masked_label, StoreLanes};
use super::{row_id, CodexOps, ID_PREFIX};
use crate::acting_events::Target;
use crate::acting_ops::{bad, text_arg};
use notchling_engine::accounts::codex::store::lane::{
    drop_session_account, session_account, set_session_account_pruning, AccountIssue, LaneError,
};
use notchling_engine::accounts::ids::is_hex_id;
use notchling_engine::organizations::Organizations;
use notchling_engine::providers::{AccountProvider, ProviderId};
use notchling_engine::tools::codex::history::{self, StageError, SyncBack};
use notchling_engine::tools::codex::list::find_rollout;
use notchling_engine::tools::codex::plan::valid_session_id;
use notchling_engine::tools::codex::turn_lane::TurnLanes;
use notchling_engine::tools::codex::writer::{self, LockError};
use notchling_engine::transcript::codex::meta;
use notchling_events::kinds::agents::ControlAction;
use notchling_events::Ref;
use notchling_local_api::{ApiError, ErrorCode};
use notchling_locale::chat;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_ACCOUNT_BYTES: usize = 200;

fn failed(why: &str, reason: &str) -> ApiError {
    ApiError::new(ErrorCode::Failed, why).with_reason(reason)
}

fn forbidden(why: &str, reason: &str) -> ApiError {
    ApiError::new(ErrorCode::Forbidden, why).with_reason(reason)
}

fn bad_why(why: &str, reason: &str) -> ApiError {
    bad(why).with_reason(reason)
}

fn find_in_any(shared_sessions: &Path, lane_homes: &[PathBuf], session: &str) -> Option<PathBuf> {
    if let Some(path) = find_rollout(shared_sessions, session) {
        return Some(path);
    }
    for lane_home in lane_homes {
        let sessions = lane_home.join("sessions");
        if std::fs::symlink_metadata(&sessions)
            .is_ok_and(|meta| !meta.file_type().is_symlink() && meta.is_dir())
        {
            if let Some(path) = find_rollout(&sessions, session) {
                return Some(path);
            }
        }
    }
    None
}

fn session_account_arg(args: &Value) -> Result<&str, ApiError> {
    let account = text_arg(args, "account")?;
    if account.is_empty()
        || account.len() > MAX_ACCOUNT_BYTES
        || account.chars().any(char::is_control)
    {
        return Err(bad_why("account is a saved account id or active", "usage"));
    }
    Ok(account)
}

fn matches_codex_move(args: &Value) -> Option<bool> {
    match args.get("tool") {
        Some(Value::String(tool)) => Some(tool == "codex"),
        Some(Value::Null) | None => Some(
            args.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| id.starts_with(ID_PREFIX)),
        ),
        Some(_) => None,
    }
}

struct FolderOwner {
    organization: String,
    assigned: bool,
}

fn folder_owner(lanes: &StoreLanes, home: &Path, rollout: &Path) -> Option<FolderOwner> {
    let orgs = Organizations::new(lanes.data_dir()).with_home(home);
    let view = orgs.view();
    if view.is_closed() {
        None
    } else {
        meta(&rollout.to_string_lossy()).map(|m| {
            let found = view.folder_here(Path::new(&m.cwd), home);
            FolderOwner {
                assigned: found.folder.is_some(),
                organization: found.organization,
            }
        })
    }
}

fn resolve_target_raw(lanes: &StoreLanes, account: &str) -> Result<String, ApiError> {
    if !is_hex_id(account, "acct-") {
        return Ok(account.to_string());
    }
    let state = lanes.store().state();
    state
        .accounts
        .iter()
        .find(|a| lanes.ids().id(ProviderId::CODEX, &a.id).as_deref() == Some(account))
        .map(|a| a.id.clone())
        .ok_or_else(|| bad_why(chat::codex_move_unknown_account(), "no_account"))
}

impl CodexOps {
    pub fn attach_store_lanes(&self, lanes: Arc<StoreLanes>) {
        let _ = self.account_lookup.set(lanes.session_account_lookup());
        self.attach_lanes(lanes.clone());
        let _ = self.store_lanes.set(lanes);
    }

    pub fn attach_accounts_changed(&self, changed: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.accounts_changed.set(changed);
    }

    pub fn store_lanes(&self) -> Option<&Arc<StoreLanes>> {
        self.store_lanes.get()
    }

    #[cfg(test)]
    pub(super) fn set_on_bring_home(&self, hook: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.on_bring_home.set(hook);
    }

    pub fn move_busy(&self, session: &str) -> Option<&'static str> {
        if self.runs.is_running(session)
            || self.runs.is_moving(session)
            || self.left_running(session)
        {
            Some("turn_running")
        } else if self.writer_locked(session) {
            Some("open_elsewhere")
        } else {
            None
        }
    }

    pub(crate) fn move_target(&self, args: &Value) -> Option<Target> {
        if matches_codex_move(args) != Some(true) {
            return None;
        }
        let session = args
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| id.strip_prefix(ID_PREFIX))
            .filter(|s| valid_session_id(s))?;
        let account = args
            .get("account")
            .and_then(Value::as_str)
            .filter(|a| !a.is_empty() && *a != "active")
            .and_then(|value| {
                let lanes = self.store_lanes.get()?;
                if is_hex_id(value, "acct-") {
                    Some(value.to_string())
                } else {
                    lanes.ids().id(ProviderId::CODEX, value)
                }
            });
        Some(Target {
            action: ControlAction::Move,
            command: None,
            session: Some(Ref::new(session)),
            folder: None,
            account,
        })
    }

    pub(crate) fn move_session_if_codex(&self, args: &Value) -> Option<Result<Value, ApiError>> {
        match matches_codex_move(args) {
            Some(true) => Some(self.move_session(args)),
            Some(false) => None,
            None => Some(Err(bad_why("tool is a string", "usage"))),
        }
    }

    pub(crate) fn move_session(&self, args: &Value) -> Result<Value, ApiError> {
        let session = Self::session_arg(args)?;
        let account = session_account_arg(args)?;
        let following_active = account == "active";
        let lanes = self
            .store_lanes
            .get()
            .ok_or_else(|| failed(chat::codex_account_unavailable(), "unavailable"))?;
        if !following_active && !lanes.supported() {
            return Err(failed(chat::codex_move_unsupported(), "unsupported"));
        }
        let (target_raw_id, target_account) = if following_active {
            (None, None)
        } else {
            let raw = resolve_target_raw(lanes, account)?;
            match lanes.store().account_issue(&raw) {
                Some(AccountIssue::Removed) => {
                    return Err(bad_why(chat::codex_move_unknown_account(), "no_account"));
                }
                Some(AccountIssue::SignedOut) => {
                    return Err(forbidden(chat::codex_account_signed_out(), "signed_out"));
                }
                Some(AccountIssue::Unavailable) => {
                    return Err(failed(chat::codex_account_unavailable(), "unavailable"));
                }
                None => {}
            }
            let opaque = lanes
                .ids()
                .id(ProviderId::CODEX, &raw)
                .ok_or_else(|| failed(chat::codex_account_unavailable(), "unavailable"))?;
            let state = lanes.store().state();
            let email = state
                .accounts
                .iter()
                .find(|a| a.id == raw)
                .map(|a| a.email.as_str())
                .unwrap_or("");
            let label = masked_label(email, Some(&opaque));
            (Some(raw), Some((opaque, label)))
        };

        let guard = self
            .runs
            .try_begin_move(&session)
            .map_err(|_| failed(chat::codex_move_running(), "turn_running"))?;
        let lane_homes = lanes.lane_homes();
        let rollout = find_in_any(&self.sessions_dir(), &lane_homes, &session)
            .ok_or_else(|| bad_why(chat::codex_move_no_session(), "no_session"))?;
        if self.left_running(&session) {
            return Err(failed(chat::codex_move_running(), "turn_running"));
        }
        let shared_lock = match writer::lock(&self.setup.codex_home, &session) {
            Ok(lock) => lock,
            Err(LockError::Taken) => {
                return Err(failed(chat::codex_open_elsewhere(), "open_elsewhere"));
            }
            Err(LockError::Io) => {
                return Err(failed(chat::codex_account_unavailable(), "unavailable"));
            }
        };
        let extra_homes = lanes.extra_homes();
        if writer::locked_in_any(extra_homes.iter().map(PathBuf::as_path), &session) {
            return Err(failed(chat::codex_open_elsewhere(), "open_elsewhere"));
        }
        let recorded = session_account(lanes.data_dir(), &session).map_err(|err| match err {
            LaneError::StoreBusy => failed(chat::codex_account_unavailable(), "store_busy"),
            _ => failed(chat::codex_move_record_damaged(), "record_damaged"),
        })?;
        let state = lanes.store().state();
        let is_saved = |raw: &str| state.accounts.iter().any(|a| a.id == raw);
        let recorded_removed = recorded.as_deref().is_some_and(|raw| !is_saved(raw));
        let present_raw = recorded.as_deref().or(state.active_id.as_deref());
        let target_raw = if following_active {
            state.active_id.as_deref()
        } else {
            target_raw_id.as_deref()
        };
        if let Some(target_raw) = target_raw {
            let (present_org, assigned) = match present_raw.filter(|raw| is_saved(raw)) {
                Some(raw) => (lanes.account_org(raw, &self.setup.home), true),
                None => folder_owner(lanes, &self.setup.home, &rollout)
                    .map_or((None, false), |f| (Some(f.organization), f.assigned)),
            };
            if !(following_active && recorded_removed && !assigned) {
                let Some(present_org) = present_org else {
                    return Err(forbidden(
                        chat::codex_move_unknown_organization(),
                        "unknown_owner",
                    ));
                };
                let Some(target_org) = lanes.account_org(target_raw, &self.setup.home) else {
                    return Err(forbidden(
                        chat::codex_move_unknown_organization(),
                        "unknown_owner",
                    ));
                };
                if present_org != target_org {
                    return Err(forbidden(
                        chat::codex_move_other_organization(),
                        "other_organization",
                    ));
                }
            }
        }

        #[cfg(test)]
        if let Some(hook) = self.on_bring_home.get() {
            hook();
        }
        match history::bring_home(&self.setup.codex_home, &lane_homes, &session) {
            Ok(SyncBack::Deferred) | Err(StageError::Locked) => {
                return Err(failed(chat::codex_open_elsewhere(), "open_elsewhere"));
            }
            Ok(SyncBack::Conflict) | Err(StageError::Conflict) => {
                return Err(failed(chat::codex_history_conflict(), "history_conflict"));
            }
            Ok(SyncBack::Io) | Err(_) => {
                return Err(failed(chat::codex_history_pending(), "history_pending"));
            }
            Ok(_) => {}
        }

        let written = if following_active {
            drop_session_account(lanes.data_dir(), &session)
        } else {
            let raw = target_raw_id
                .as_deref()
                .ok_or_else(|| failed(chat::codex_account_unavailable(), "unavailable"))?;
            set_session_account_pruning(
                lanes.data_dir(),
                &self.sessions_dir(),
                &lane_homes,
                &session,
                raw,
            )
        };
        if let Err(err) = written {
            return Err(match err {
                LaneError::Full => failed(chat::codex_move_record_full(), "full"),
                LaneError::StoreBusy => failed(chat::codex_account_unavailable(), "store_busy"),
                _ => failed(chat::codex_account_unavailable(), "unavailable"),
            });
        }
        drop(shared_lock);
        drop(guard);

        self.sink.changed(&session, false);
        if let Some(changed) = self.accounts_changed.get() {
            changed();
        }
        let account_json =
            target_account.map(|(opaque, label)| json!({"id": opaque, "label": label}));
        Ok(json!({
            "id": row_id(&session),
            "session": session,
            "account": account_json,
            "followingActive": following_active,
        }))
    }
}
