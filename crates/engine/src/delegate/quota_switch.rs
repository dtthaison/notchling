use super::options::Tool;
use super::quota::{self, Detected, Out};
use crate::limits::logic::DEFAULT_BLOCK;
use serde::{Deserialize, Serialize};
use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::Instant;

pub(crate) fn valid_seat_account(account: &str) -> bool {
    !account.is_empty()
        && account
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn named_seat_dir(state: &Path, folder: &str, account: &str) -> Option<std::path::PathBuf> {
    if !valid_seat_account(account) {
        return None;
    }
    let root = state.join(folder);
    let dir = root.join(account);
    for path in [state, &root, &dir] {
        notchling_platform::files::ensure_private_dir(path).ok()?;
        if !std::fs::symlink_metadata(path).ok()?.is_dir() {
            return None;
        }
    }
    Some(dir)
}

pub(crate) fn seat_dir(state: &Path, tool: Tool, account: &str) -> Option<std::path::PathBuf> {
    named_seat_dir(state, &format!("{}-delegates", tool.raw()), account)
}

pub(crate) fn lane_dir(state: &Path, tool: Tool, account: &str) -> Option<std::path::PathBuf> {
    named_seat_dir(state, &format!("{}-lanes", tool.raw()), account)
}

pub fn try_gate(dir: &Path, tool: Tool, exclusive: bool) -> Result<File, TryLockError> {
    notchling_platform::files::ensure_private_dir(dir)
        .map_err(|e| TryLockError::Error(std::io::Error::other(e)))?;
    let mut options = File::options();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options
        .open(dir.join(format!("delegate-{}.lock", tool.raw())))
        .map_err(TryLockError::Error)?;
    if exclusive {
        file.try_lock()?;
    } else {
        file.try_lock_shared()?;
    }
    Ok(file)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelQuota {
    pub model: Option<String>,
    pub out: Out,
    pub expires_at: f64,
    #[serde(default)]
    pub recorded_at: Option<f64>,
}

impl ModelQuota {
    pub fn new(tool: Tool, model: Option<&str>, hit: &Detected, now: f64) -> Self {
        let out = quota::out_of(tool, model, hit, now);
        Self {
            model: model
                .filter(|m| {
                    tool == Tool::Agy
                        && (hit.label == "individual" || quota::pool_name(tool, m).is_none())
                })
                .map(str::to_ascii_lowercase),
            expires_at: out.resets_at.unwrap_or(now + DEFAULT_BLOCK),
            recorded_at: Some(now),
            out,
        }
    }

    pub fn applies(&self, tool: Tool, model: &str, now: f64) -> bool {
        self.expires_at > now
            && match &self.model {
                Some(only) => only.is_empty() || only.eq_ignore_ascii_case(model),
                None => {
                    self.out.pool.is_empty()
                        || self.out.pool.eq_ignore_ascii_case(tool.title())
                        || quota::pool_name(tool, model)
                            .is_some_and(|pool| quota::pool_matches(&self.out.pool, pool))
                }
            }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AccountQuota {
    pub account: String,
    pub hits: Vec<ModelQuota>,
}

impl AccountQuota {
    pub fn blocked(&self, tool: Tool, model: &str, now: f64) -> Option<Out> {
        self.hits
            .iter()
            .filter(|hit| hit.applies(tool, model, now))
            .max_by(|a, b| a.expires_at.total_cmp(&b.expires_at))
            .map(|hit| hit.out.clone())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Progress {
    Pending,
    Switched { account: String },
    NoRoom { tried: Vec<String> },
    Ignored,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub account: String,
    pub model: Option<String>,
    pub hit: Detected,
}

pub type AgyFinish = Box<dyn FnOnce(&mut super::outcome::Outcome, &mut dyn std::io::Write) -> bool>;

pub trait QuotaSwitch: Send + Sync {
    fn current(&self, tool: Tool, deadline: Instant) -> Option<AccountQuota>;

    fn report(&self, tool: Tool, report: Report, deadline: Instant) -> Progress;

    fn agy_home(
        &self,
        _account: &str,
        _options: &super::options::Options,
        _deps: &mut super::deps::Deps,
    ) -> Result<AgyFinish, String> {
        Err(crate::words::delegate::agy_not_prepared().to_string())
    }

    fn agy_reading(&self, _id: &str, _claim: &str, _left: std::time::Duration) {}

    fn codex_home(&self, _account: &str, _finish: bool, _nonce: &str, _deadline: Instant) -> bool {
        false
    }

    fn cleared(&self, _tool: Tool, _account: &str, _model: &str, _deadline: Instant) {}

    fn unmoved(&self, _tool: Tool, _account: &str, _model: &str, _deadline: Instant) {}
}
