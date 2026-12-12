use super::options::Tool;
use super::quota::{self, Detected, Out};
use crate::limits::logic::DEFAULT_BLOCK;
use serde::{Deserialize, Serialize};
use std::fs::{File, TryLockError};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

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
                Some(only) => only.eq_ignore_ascii_case(model),
                None => {
                    self.out.pool == tool.title()
                        || quota::pool_name(tool, model) == Some(self.out.pool.as_str())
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

pub trait QuotaSwitch: Send + Sync {
    fn current(&self, tool: Tool, deadline: Instant) -> Option<AccountQuota>;

    fn report(
        &self,
        tool: Tool,
        report: Report,
        deadline: Instant,
        stop: &AtomicBool,
        wait: bool,
    ) -> Progress;

    fn codex_home(&self, _account: &str, _finish: bool, _deadline: Instant) -> bool {
        false
    }

    fn cleared(&self, _tool: Tool, _account: &str, _model: &str, _deadline: Instant) {}
}
