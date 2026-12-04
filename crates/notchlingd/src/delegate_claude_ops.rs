use notchling_engine::delegate::claude_account::{self, Account, Refusal, Request};
use notchling_engine::delegate::claude_log;
use notchling_engine::limits::logic::Candidate;
use notchling_engine::limits::report::UsageReport;
use notchling_engine::limits::sources::ClaudeSource;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const SETTINGS_FILE: &str = "settings.json";

#[derive(Default)]
pub(crate) struct ClaudeDelegate {
    data_dir: Option<PathBuf>,
    source: Mutex<Option<Arc<dyn ClaudeSource>>>,
}

pub(crate) fn accounts_of(source: &dyn ClaudeSource) -> Vec<Account> {
    source
        .accounts()
        .into_iter()
        .map(|info| {
            let report = source
                .usage(&info.id)
                .map(|usage| UsageReport::from_account(&usage));
            let candidate =
                Candidate::from_report(&info.id, report.as_ref(), None, info.needs_login);
            let used = match (candidate.session, candidate.week) {
                (Some(session), Some(week)) => Some(session.max(week)),
                (session, week) => session.or(week),
            };
            Account {
                id: info.id,
                email: info.email,
                used,
                needs_login: info.needs_login,
            }
        })
        .collect()
}

pub(crate) fn caller_account(
    source: &dyn ClaudeSource,
    config_dir: Option<&str>,
) -> Option<String> {
    let dir = config_dir.map(str::trim).filter(|d| !d.is_empty());
    let lane = dir.and_then(|dir| {
        let wanted = dir.trim_end_matches('/');
        source
            .lanes()
            .into_iter()
            .find(|l| l.path.trim_end_matches('/') == wanted)
    });
    match lane {
        Some(lane) => Some(lane.account_id),
        None => source.active_id(),
    }
}

pub(crate) enum Choice {
    On(Account, Option<String>),
    Refused(Refusal),
}

pub(crate) fn choose(
    source: &dyn ClaudeSource,
    enabled: &[String],
    request: &Request,
    config_dir: Option<&str>,
) -> Result<Choice, String> {
    let accounts = accounts_of(source);
    let caller = caller_account(source, config_dir);
    let account = match claude_account::pick(request, &accounts, enabled, caller.as_deref()) {
        Ok(account) => account,
        Err(refusal) => return Ok(Choice::Refused(refusal)),
    };
    let lane = source
        .lanes()
        .into_iter()
        .find(|l| l.account_id == account.id);
    let dir = match lane {
        Some(lane) => Some(lane.path),
        None if source.active_id().as_deref() == Some(account.id.as_str()) => None,
        None => Some(source.open_lane(&account.id)?),
    };
    Ok(Choice::On(account, dir))
}

impl ClaudeDelegate {
    pub fn open(data_dir: PathBuf) -> ClaudeDelegate {
        ClaudeDelegate {
            data_dir: Some(data_dir),
            source: Mutex::new(None),
        }
    }

    pub fn set_source(&self, source: Arc<dyn ClaudeSource>) {
        *self.source.lock().unwrap_or_else(|e| e.into_inner()) = Some(source);
    }

    fn source(&self) -> Option<Arc<dyn ClaudeSource>> {
        self.source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn account(&self, args: &Value) -> Result<Value, ApiError> {
        let Some(source) = self.source() else {
            return Err(ApiError::internal(
                "Accounts are off, so no Claude account can be picked.",
            ));
        };
        let request = Request::parse(args.get("account").and_then(Value::as_str));
        let config_dir = args.get("config_dir").and_then(Value::as_str);
        let settings = self.data_dir.as_ref().map(|d| d.join(SETTINGS_FILE));
        let enabled = claude_account::enabled(settings.as_deref());
        match choose(source.as_ref(), &enabled, &request, config_dir) {
            Ok(Choice::On(account, dir)) => Ok(json!({
                "id": account.id,
                "email": account.email,
                "configDir": dir,
            })),
            Ok(Choice::Refused(refusal)) => Ok(json!({
                "refused": {
                    "code": refusal.code(),
                    "message": refusal.message(),
                    "ask": refusal.ask(),
                }
            })),
            Err(message) => Err(ApiError::internal(message)),
        }
    }
}

pub(crate) struct Done {
    pub notice: Option<String>,
}

impl ClaudeDelegate {
    pub fn done(&self, args: &Value, now: f64) -> Result<Done, ApiError> {
        let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::to_string);
        let account = text("account")
            .filter(|a| !a.is_empty())
            .ok_or_else(|| ApiError::bad_request("delegate.claude_done takes {\"account\": id}"))?;
        let entry = claude_log::Entry {
            at: now,
            email: text("email").unwrap_or_else(|| account.clone()),
            account,
            model: text("model"),
            session: text("session"),
            tokens: args.get("tokens").and_then(Value::as_u64),
            cost_usd: args.get("cost_usd").and_then(Value::as_f64),
            ok: args.get("ok").and_then(Value::as_bool).unwrap_or(true),
        };
        if let Some(source) = self.source() {
            let _ = source.sync_lane_login(&entry.account);
        }
        let Some(dir) = &self.data_dir else {
            return Ok(Done { notice: None });
        };
        let first = claude_log::append(&claude_log::path(dir), &entry)
            .map_err(|e| ApiError::internal(format!("Couldn't write the delegation log: {e}")))?;
        Ok(Done {
            notice: first.then(|| notchling_locale::delegate::claude_notice(&entry.email)),
        })
    }
}

#[cfg(test)]
#[path = "delegate_claude_ops_tests.rs"]
mod tests;
