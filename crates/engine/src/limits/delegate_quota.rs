use crate::delegate::options::Tool;
use crate::delegate::quota_switch::{AccountQuota, ModelQuota, Progress, Report};
use crate::store;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

pub use crate::docfile::{DELEGATE_QUOTA_AGY as AGY_DOC, DELEGATE_QUOTA_CODEX as CODEX_DOC};
pub const CLAUDE_DOC: &str = "daemon/delegate-quota-claude";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    pub account: String,
    pub requested_model: Option<String>,
    pub quota: ModelQuota,
    pub progress: Progress,
    #[serde(default)]
    pub at: f64,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unsaid: bool,
}

pub fn cleared_by_reading(
    tool: Tool,
    report: Option<&super::report::UsageReport>,
    hit: &ModelQuota,
    now: f64,
) -> bool {
    report.is_some_and(|report| {
        cleared_by(
            tool,
            hit,
            report.fetched,
            report.bars().map(|bar| (bar.percent, bar.resets_at)),
            now,
        )
    })
}

pub fn cleared_by(
    tool: Tool,
    hit: &ModelQuota,
    fetched: f64,
    bars: impl Iterator<Item = (f64, Option<f64>)>,
    now: f64,
) -> bool {
    let mut live = bars
        .filter(|(_, resets_at)| resets_at.is_none_or(|at| at > now))
        .peekable();
    tool == Tool::Codex
        && hit.out.resets_at.is_none()
        && hit.recorded_at.is_none_or(|at| at < fetched)
        && now - fetched <= crate::delegate::quota::FRESH_AGE_SECS
        && live.peek().is_some()
        && live.all(|(percent, _)| percent < crate::delegate::pool::FULL_AT)
}

pub fn show_hits(
    report: &mut Option<super::report::UsageReport>,
    hits: &[Entry],
    account: &str,
    tool: Tool,
    now: f64,
) {
    use super::report::{Bar, BarKind, Group, UsageReport};
    use crate::delegate::quota::pool_matches;
    let reading = report.clone();
    for hit in hits.iter().filter(|h| {
        h.account == account
            && h.quota.expires_at > now
            && !cleared_by_reading(tool, reading.as_ref(), &h.quota, now)
    }) {
        let report = report.get_or_insert_with(|| UsageReport {
            groups: Vec::new(),
            fetched: hit.at,
        });
        let pool = &hit.quota.out.pool;
        let position = report.groups.iter().position(|g| {
            matches!(tool, Tool::Codex | Tool::Claude)
                || g.name.as_deref().is_some_and(|n| pool_matches(pool, n))
        });
        let index = position.unwrap_or_else(|| {
            report.groups.push(Group {
                name: Some(pool.clone()),
                bars: Vec::new(),
            });
            report.groups.len() - 1
        });
        let bars = &mut report.groups[index].bars;
        let (kind, label) = if let Some(model) = hit.quota.model.as_deref() {
            (BarKind::Other, model)
        } else if matches!(hit.label.as_str(), "weekly" | "week" | "Week") {
            (BarKind::Week, "Week")
        } else {
            (BarKind::Session, "5h")
        };
        let until = hit.quota.expires_at;
        if let Some(bar) = bars
            .iter_mut()
            .find(|b| b.kind == kind && (kind != BarKind::Other || b.label == label))
        {
            if bar.percent < 100.0 || bar.resets_at.is_none_or(|at| at < until) {
                bar.percent = 100.0;
                bar.resets_at = Some(until);
                bar.projected = false;
            }
        } else {
            bars.push(Bar {
                kind,
                label: label.into(),
                percent: 100.0,
                resets_at: Some(until),
                projected: false,
            });
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    last_id: u64,
    entries: Vec<Entry>,
}

#[derive(Default)]
pub struct DelegateQuota {
    state: Mutex<State>,
    file: Option<(PathBuf, &'static str)>,
}

impl DelegateQuota {
    pub fn open(dir: &Path, tool: Tool) -> Self {
        let doc = match tool {
            Tool::Codex => CODEX_DOC,
            Tool::Agy => AGY_DOC,
            Tool::Claude => CLAUDE_DOC,
        };
        let state = store::doc(dir, doc)
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self {
            state: Mutex::new(state),
            file: Some((dir.to_owned(), doc)),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, state: &State) {
        if let Some((dir, doc)) = &self.file {
            if let Ok(text) = serde_json::to_string(state) {
                let _ = store::put_doc(dir, doc, &text);
            }
        }
    }

    pub fn record(&self, tool: Tool, report: Report, now: f64) -> Entry {
        let quota = ModelQuota::new(tool, report.model.as_deref(), &report.hit, now);
        let label = report.hit.label.clone();
        let mut state = self.lock();
        state.entries.retain(|entry| entry.quota.expires_at > now);
        if let Some(index) = state.entries.iter().position(|entry| {
            entry.account == report.account
                && entry.quota.model == quota.model
                && entry.quota.out.pool == quota.out.pool
        }) {
            let entry = &state.entries[index];
            if tool == Tool::Claude || entry.progress == Progress::Pending {
                return entry.clone();
            }
            state.entries.remove(index);
        }
        state.last_id += 1;
        let entry = Entry {
            id: state.last_id,
            account: report.account,
            requested_model: report.model,
            quota,
            progress: Progress::Pending,
            at: now,
            label,
            unsaid: false,
        };
        state.entries.push(entry.clone());
        self.save(&state);
        entry
    }

    pub fn finish(&self, id: u64, progress: Progress) {
        let mut state = self.lock();
        if let Some(entry) = state.entries.iter_mut().find(|entry| entry.id == id) {
            entry.unsaid = matches!(progress, Progress::NoRoom { .. });
            entry.progress = progress;
            self.save(&state);
        }
    }

    pub fn unmoved(&self, account: &str, tool: Tool, model: &str, now: f64) -> bool {
        let mut state = self.lock();
        let mut found = false;
        for entry in state.entries.iter_mut().filter(|entry| {
            entry.account == account
                && matches!(entry.progress, Progress::Switched { .. })
                && entry.quota.applies(tool, model, now)
        }) {
            entry.unsaid = true;
            found = true;
        }
        if found {
            self.save(&state);
        }
        found
    }

    pub fn take_unsaid(&self, now: f64) -> Vec<Entry> {
        let mut state = self.lock();
        if !state.entries.iter().any(|entry| entry.unsaid) {
            return Vec::new();
        }
        let taken = state
            .entries
            .iter_mut()
            .filter(|entry| entry.unsaid)
            .map(|entry| {
                entry.unsaid = false;
                entry.clone()
            })
            .filter(|entry| entry.quota.expires_at > now)
            .collect();
        self.save(&state);
        taken
    }

    pub fn status(&self, id: u64, now: f64) -> Progress {
        self.lock()
            .entries
            .iter()
            .find(|entry| entry.id == id && entry.quota.expires_at > now)
            .map_or(Progress::Ignored, |entry| entry.progress.clone())
    }

    pub fn pending(&self, now: f64) -> Vec<Entry> {
        self.lock()
            .entries
            .iter()
            .filter(|entry| entry.quota.expires_at > now && entry.progress == Progress::Pending)
            .cloned()
            .collect()
    }

    pub fn snapshot(&self, account: String, now: f64) -> AccountQuota {
        let hits = self
            .lock()
            .entries
            .iter()
            .filter(|entry| entry.account == account && entry.quota.expires_at > now)
            .map(|entry| entry.quota.clone())
            .collect();
        AccountQuota { account, hits }
    }

    pub fn blocked(&self, tool: Tool, model: &str, now: f64) -> Vec<String> {
        let mut tried: Vec<_> = self
            .lock()
            .entries
            .iter()
            .filter(|entry| entry.quota.applies(tool, model, now))
            .map(|entry| entry.account.clone())
            .collect();
        tried.sort_unstable();
        tried.dedup();
        tried
    }

    pub fn hits(&self, now: f64) -> Vec<Entry> {
        self.lock()
            .entries
            .iter()
            .filter(|entry| entry.quota.expires_at > now)
            .cloned()
            .collect()
    }

    pub fn forget(&self, id: u64) {
        let mut state = self.lock();
        let before = state.entries.len();
        state.entries.retain(|entry| entry.id != id);
        if state.entries.len() != before {
            self.save(&state);
        }
    }

    pub fn clear(&self, account: &str, tool: Tool, model: &str, now: f64) -> bool {
        let mut state = self.lock();
        let before = state.entries.len();
        state
            .entries
            .retain(|entry| !(entry.account == account && entry.quota.applies(tool, model, now)));
        let removed = state.entries.len() != before;
        if removed {
            self.save(&state);
        }
        removed
    }

    pub fn pool_blocked(&self, account: &str, pool: &str, now: f64) -> bool {
        self.lock().entries.iter().any(|entry| {
            entry.account == account
                && entry.quota.expires_at > now
                && entry.quota.model.is_none()
                && entry.quota.out.pool == pool
        })
    }
}

#[cfg(test)]
#[path = "delegate_quota_tests.rs"]
mod tests;
