use notchling_engine::delegate::claude_account::{self, Account, Refusal, Request};
use notchling_engine::delegate::claude_jobs::{self, Job};
use notchling_engine::delegate::claude_log;
use notchling_engine::delegate::options::{Tool, DEFAULT_TIMEOUT_SECS};
use notchling_engine::delegate::switches;
use notchling_engine::limits::logic::Candidate;
use notchling_engine::limits::report::UsageReport;
use notchling_engine::limits::sources::ClaudeSource;
use notchling_local_api::ApiError;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub const SETTINGS_FILE: &str = "settings.json";

#[derive(Default)]
pub(crate) struct ClaudeDelegate {
    data_dir: Option<PathBuf>,
    source: Mutex<Option<Arc<dyn ClaudeSource>>>,
    flow: Mutex<()>,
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

pub(crate) struct Picked {
    pub account: Account,
    pub dir: Option<String>,
    pub lane: Option<String>,
    pub opened: bool,
}

pub(crate) enum Choice {
    On(Picked),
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
    let picked = match lane {
        Some(lane) => Picked {
            account,
            dir: Some(lane.path),
            lane: Some(lane.name),
            opened: false,
        },
        None if source.active_id().as_deref() == Some(account.id.as_str()) => Picked {
            account,
            dir: None,
            lane: None,
            opened: false,
        },
        None => {
            let path = source.open_lane(&account.id)?;
            let wanted = path.trim_end_matches('/');
            let name = source
                .lanes()
                .into_iter()
                .find(|l| l.path.trim_end_matches('/') == wanted)
                .map(|l| l.name);
            Picked {
                account,
                dir: Some(path),
                lane: name,
                opened: true,
            }
        }
    };
    Ok(Choice::On(picked))
}

fn refused(code: &str, message: &str, ask: &str, command: Option<String>) -> Value {
    let mut refused = json!({"code": code, "message": message, "ask": ask});
    if let Some(command) = command {
        refused["command"] = json!(command);
    }
    json!({"refused": refused})
}

fn now_of_clock() -> f64 {
    notchling_engine::transcript::util::now_secs()
}

const MAX_TOKENS: u64 = 1_000_000_000;
const MAX_COST_USD: f64 = 100_000.0;
const MAX_TIMEOUT_SECS: u64 = 7 * 86_400;
const MAX_TEXT: usize = 200;

fn short(text: Option<String>) -> Option<String> {
    text.map(|t| t.chars().take(MAX_TEXT).collect())
}

impl ClaudeDelegate {
    pub fn open(data_dir: PathBuf) -> ClaudeDelegate {
        ClaudeDelegate {
            data_dir: Some(data_dir),
            source: Mutex::new(None),
            flow: Mutex::new(()),
        }
    }

    pub fn set_source(&self, source: Arc<dyn ClaudeSource>) {
        *self.source.lock().unwrap_or_else(|e| e.into_inner()) = Some(source);
        self.sweep(now_of_clock());
    }

    fn source(&self) -> Option<Arc<dyn ClaudeSource>> {
        self.source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn jobs_file(&self) -> Option<PathBuf> {
        self.data_dir.as_deref().map(claude_jobs::path)
    }

    fn flow(&self) -> std::sync::MutexGuard<'_, ()> {
        self.flow.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn sweep(&self, now: f64) {
        let (Some(source), Some(file)) = (self.source(), self.jobs_file()) else {
            return;
        };
        let _flow = self.flow();
        self.sweep_locked(source.as_ref(), &file, now);
    }

    fn sweep_locked(&self, source: &dyn ClaudeSource, file: &Path, now: f64) {
        let Ok(ended) = claude_jobs::sweep(file, now) else {
            return;
        };
        for lane in &ended.close {
            let account = ended
                .jobs
                .iter()
                .find(|j| j.opened && j.lane.as_deref() == Some(lane))
                .map(|j| j.account.clone())
                .unwrap_or_default();
            self.close(source, file, lane, &account, now);
        }
    }

    fn close(&self, source: &dyn ClaudeSource, file: &Path, lane: &str, account: &str, now: f64) {
        let still_theirs = source
            .lanes()
            .iter()
            .any(|l| l.name == lane && l.account_id == account);
        if !still_theirs {
            return;
        }
        if source.close_lane(lane).is_ok() {
            return;
        }
        let retry = Job {
            id: claude_jobs::new_id(now),
            account: account.to_string(),
            email: String::new(),
            lane: Some(lane.to_string()),
            opened: true,
            started: now,
            deadline: now,
        };
        let _ = claude_jobs::begin(file, retry);
    }

    pub fn account(&self, args: &Value, now: f64) -> Result<Value, ApiError> {
        let Some(source) = self.source() else {
            return Err(ApiError::internal(
                "Accounts are off, so no Claude account can be picked.",
            ));
        };
        let settings = self.data_dir.as_ref().map(|d| d.join(SETTINGS_FILE));
        if switches::is_off(settings.as_deref(), Tool::Claude) {
            return Ok(refused(
                "switch_off",
                &switches::refusal(Tool::Claude),
                &switches::turn_on_hint(Tool::Claude),
                Some(switches::turn_on_command(Tool::Claude)),
            ));
        }
        let request = Request::parse(args.get("account").and_then(Value::as_str));
        let config_dir = args.get("config_dir").and_then(Value::as_str);
        let timeout = args
            .get("timeout_secs")
            .and_then(Value::as_u64)
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(1, MAX_TIMEOUT_SECS);
        let enabled = claude_account::enabled(settings.as_deref());
        let file = self.jobs_file();
        let _flow = self.flow();
        if let Some(file) = &file {
            self.sweep_locked(source.as_ref(), file, now);
        }
        let picked = match choose(source.as_ref(), &enabled, &request, config_dir) {
            Ok(Choice::On(picked)) => picked,
            Ok(Choice::Refused(refusal)) => {
                return Ok(refused(
                    refusal.code(),
                    &refusal.message(),
                    &refusal.ask(),
                    None,
                ))
            }
            Err(message) => return Err(ApiError::internal(message)),
        };
        let Picked {
            account,
            dir,
            lane,
            opened,
        } = picked;
        let mut job = Job {
            id: claude_jobs::new_id(now),
            account: account.id.clone(),
            email: account.email.clone(),
            lane: lane.clone(),
            opened,
            started: now,
            deadline: now + timeout as f64,
        };
        if let Some(file) = &file {
            if let Some(lane) = &lane {
                job.opened = opened || claude_jobs::owns_lane(file, lane);
            }
            if let Err(e) = claude_jobs::begin(file, job.clone()) {
                if opened {
                    if let Some(lane) = &lane {
                        let _ = source.close_lane(lane);
                    }
                }
                return Err(ApiError::internal(format!(
                    "Couldn't record the delegated job: {e}"
                )));
            }
        }
        Ok(json!({
            "id": account.id,
            "email": account.email,
            "configDir": dir,
            "job": job.id,
        }))
    }
}

pub(crate) struct Done {
    pub notice: Option<String>,
    pub account: String,
}

impl ClaudeDelegate {
    pub fn done(&self, args: &Value, now: f64) -> Result<Done, ApiError> {
        let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::to_string);
        let id = text("job")
            .filter(|j| !j.is_empty())
            .ok_or_else(|| ApiError::bad_request("delegate.claude_done takes {\"job\": id}"))?;
        let unknown = || {
            ApiError::bad_request(
                "That delegated job isn't running: its id is unknown or it already finished.",
            )
        };
        let file = self.jobs_file().ok_or_else(unknown)?;
        let _flow = self.flow();
        let (job, close) = claude_jobs::finish(&file, &id)
            .map_err(|e| ApiError::internal(format!("Couldn't read the delegated jobs: {e}")))?
            .ok_or_else(unknown)?;
        if let Some(source) = self.source() {
            if close.is_empty() {
                let _ = source.sync_lane_login(&job.account);
            }
            for lane in &close {
                self.close(source.as_ref(), &file, lane, &job.account, now);
            }
        }
        let entry = claude_log::Entry {
            at: now,
            email: job.email.clone(),
            account: job.account.clone(),
            model: short(text("model")),
            session: short(text("session")),
            tokens: args
                .get("tokens")
                .and_then(Value::as_u64)
                .map(|t| t.min(MAX_TOKENS)),
            cost_usd: args
                .get("cost_usd")
                .and_then(Value::as_f64)
                .filter(|c| c.is_finite())
                .map(|c| c.clamp(0.0, MAX_COST_USD)),
            ok: args.get("ok").and_then(Value::as_bool).unwrap_or(true),
        };
        let Some(dir) = &self.data_dir else {
            return Ok(Done {
                notice: None,
                account: job.account,
            });
        };
        let first = claude_log::append(&claude_log::path(dir), &entry)
            .map_err(|e| ApiError::internal(format!("Couldn't write the delegation log: {e}")))?;
        Ok(Done {
            notice: first.then(|| notchling_locale::delegate::claude_notice(&entry.email)),
            account: job.account,
        })
    }
}

#[cfg(test)]
#[path = "delegate_claude_ops_tests.rs"]
mod tests;
