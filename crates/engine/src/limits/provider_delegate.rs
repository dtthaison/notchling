use super::{ProviderLimitWatcher, UsageWindow};
use crate::delegate::options::Tool;
use crate::delegate::quota::pool_name;
use crate::delegate::quota_switch::{try_gate, Progress};
use crate::limits::delegate_quota::{DelegateQuota, Entry};
use crate::limits::logic::{pick_target, Candidate, Fired};
use crate::limits::mode::LimitMode;
use crate::limits::sources::ProviderAccountInfo;
use crate::limits::text::climb;
use std::fs::{File, TryLockError};
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct WatchQuota {
    pub tool: Tool,
    pub quota: Arc<DelegateQuota>,
    pub gate_dir: Option<PathBuf>,
}

impl ProviderLimitWatcher {
    pub(super) fn take_gate(&self) -> Result<Option<File>, TryLockError> {
        match &self.delegate {
            Some(WatchQuota {
                tool,
                gate_dir: Some(dir),
                ..
            }) => try_gate(dir, *tool, true).map(Some),
            _ => Ok(None),
        }
    }

    pub(super) fn check_delegate(&mut self, now: f64, mode: LimitMode) -> bool {
        let Some(WatchQuota { tool, quota, .. }) = &self.delegate else {
            return false;
        };
        let (tool, quota) = (*tool, quota.clone());
        let pending = quota.pending(now);
        if pending.is_empty() {
            return false;
        }
        if mode == LimitMode::Off {
            for entry in pending {
                quota.finish(entry.id, Progress::Ignored);
            }
            return false;
        }
        let accounts = self.source.accounts();
        let active = self.source.active_id();
        for entry in pending {
            let Some(from) = accounts.iter().find(|a| a.id == entry.account) else {
                quota.finish(entry.id, Progress::Ignored);
                continue;
            };
            if mode == LimitMode::Notify || tool == Tool::Codex {
                self.announce_hit(from, &entry, now);
                quota.finish(entry.id, Progress::Ignored);
                continue;
            }
            let model = entry.requested_model.as_deref().unwrap_or_default();
            let group = pool_name(tool, model);
            let tried = quota.blocked(tool, model, now);
            let mut candidates: Vec<_> = accounts
                .iter()
                .filter(|a| !tried.contains(&a.id))
                .map(|a| self.delegate_candidate(a, group, now))
                .collect();
            let switch_at = (self.switch_at)();
            if active.as_deref() != Some(from.id.as_str()) {
                candidates.retain(|candidate| Some(&candidate.id) == active.as_ref());
                let progress = pick_target(&candidates, None, now, switch_at, &self.blocked)
                    .map_or(Progress::Ignored, |to| Progress::Switched {
                        account: to.id.clone(),
                    });
                quota.finish(entry.id, progress);
                continue;
            }
            let target = pick_target(
                &candidates,
                active.as_deref(),
                now,
                switch_at,
                &self.blocked,
            )
            .and_then(|target| accounts.iter().find(|a| a.id == target.id));
            let Some(to) = target else {
                self.announce_hit(from, &entry, now);
                quota.finish(entry.id, Progress::NoRoom { tried });
                continue;
            };
            let Ok(_gate) = self.take_gate() else {
                return true;
            };
            if !(self.can_switch_now)() {
                return true;
            }
            let progress = if self.switch(from, to, group, now) {
                Progress::Switched {
                    account: to.id.clone(),
                }
            } else {
                Progress::Ignored
            };
            quota.finish(entry.id, progress);
            return true;
        }
        tool == Tool::Codex
    }

    fn announce_hit(&self, account: &ProviderAccountInfo, entry: &Entry, now: f64) {
        self.say(&climb(
            &self.prefix(),
            &account.email,
            &Fired {
                level: 100,
                name: entry.quota.out.pool.clone(),
                window: UsageWindow {
                    percent: 100.0,
                    resets_at: entry.quota.out.resets_at,
                },
            },
            now,
            self.zone,
        ));
    }

    fn delegate_candidate(
        &self,
        account: &ProviderAccountInfo,
        group: Option<&str>,
        now: f64,
    ) -> Candidate {
        let report = self.source.usage_report(&account.id).map(|mut report| {
            if let Some(name) = group {
                report.groups.retain(|g| g.name.as_deref() == Some(name));
            }
            for group in &mut report.groups {
                group.bars.retain(|b| b.resets_at.is_none_or(|at| at > now));
            }
            report
        });
        Candidate::from_report(
            &account.id,
            report.as_ref(),
            group,
            account.needs_login || !account.switchable || self.source.quota_reached(&account.id),
        )
    }
}
