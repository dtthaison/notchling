use super::*;
use notchling_engine::limits::delegate_quota::Entry;
use notchling_engine::limits::delegate_recheck::Rechecked;
use notchling_local_api::ErrorCode;
use std::collections::HashMap;

pub(super) const RECHECK_EVERY_SECS: f64 = 60.0;

#[derive(Default)]
pub(super) struct Cooldown {
    last: HashMap<&'static str, f64>,
}

impl Cooldown {
    pub(super) fn take(&mut self, tool: &'static str, now: f64) -> Result<(), u64> {
        if let Some(last) = self.last.get(tool) {
            let wait = last + RECHECK_EVERY_SECS - now;
            if wait > 0.0 {
                return Err((wait * 1000.0).ceil() as u64);
            }
        }
        self.last.insert(tool, now);
        Ok(())
    }
}

impl ReadsOps {
    pub(super) fn recheck(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let (tool, kind, provider) = match args
            .get("tool")
            .and_then(Value::as_str)
            .and_then(Tool::from_name)
        {
            Some(Tool::Codex) => (Tool::Codex, Kind::Codex, ProviderId::CODEX),
            Some(Tool::Agy) => (Tool::Agy, Kind::Antigravity, ProviderId::ANTIGRAVITY),
            _ => {
                return Err(ApiError::bad_request("--tool is codex or agy")
                    .with_reason("unknown_tool"))
            }
        };
        let Some((org, _)) = self.mine(caller) else {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "No session: limits are rechecked for a verified session only.",
            )
            .with_reason("no_session"));
        };
        let now = (self.now)();
        let in_use = self
            .limits
            .delegate_active(tool)
            .is_some_and(|id| self.active_in(kind, Some(&id), &org));
        let (fetched, done) = if in_use {
            let taken = self
                .rechecks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(tool.raw(), now);
            if let Err(wait) = taken {
                return Err(ApiError::new(
                    ErrorCode::Failed,
                    format!(
                        "{} was rechecked less than a minute ago. Try again in {} s.",
                        tool.title(),
                        wait.div_ceil(1000)
                    ),
                )
                .with_reason("busy")
                .with_field("retryAfterMs", json!(wait)));
            }
            self.limits
                .delegate_recheck(tool, now)
                .unwrap_or_default()
        } else {
            let kept = self
                .limits
                .delegate_hits(tool, now)
                .into_iter()
                .map(|entry| (entry, "not_in_use"))
                .collect();
            (
                None,
                Rechecked {
                    cleared: Vec::new(),
                    kept,
                },
            )
        };
        let mine = |entry: &Entry| self.owner_of(kind, &entry.account).as_deref() == Some(org.as_str());
        let cleared: Vec<Value> = done
            .cleared
            .iter()
            .filter(|entry| mine(entry))
            .filter_map(|entry| {
                Some(json!({
                    "account": self.opaque_account_id(provider, &entry.account)?,
                    "model": entry.quota.model,
                    "pool": entry.quota.out.pool,
                }))
            })
            .collect();
        let kept: Vec<Value> = done
            .kept
            .iter()
            .filter(|(entry, _)| mine(entry))
            .filter_map(|(entry, reason)| {
                Some(json!({
                    "account": self.opaque_account_id(provider, &entry.account)?,
                    "model": entry.quota.model,
                    "pool": entry.quota.out.pool,
                    "resetsAt": entry.quota.out.resets_at,
                    "reason": reason,
                }))
            })
            .collect();
        Ok(json!({
            "tool": tool.raw(),
            "fetchedAt": fetched,
            "cleared": cleared,
            "kept": kept,
        }))
    }
}
