use super::{ProviderLimitWatcher, UsageWindow};
use crate::delegate::options::Tool;
use crate::delegate::quota_switch::{try_gate, Progress};
use crate::limits::delegate_quota::{DelegateQuota, Entry};
use crate::limits::logic::Fired;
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
        let Some(WatchQuota { quota, .. }) = &self.delegate else {
            return false;
        };
        let pending = quota.pending(now);
        let unsaid = quota.take_unsaid(now);
        if pending.is_empty() && unsaid.is_empty() {
            return false;
        }
        let accounts = self.source.accounts();
        for entry in pending.iter().chain(&unsaid) {
            if mode != LimitMode::Off {
                if let Some(from) = accounts.iter().find(|a| a.id == entry.account) {
                    self.announce_hit(from, entry, now);
                }
            }
        }
        for entry in pending {
            quota.finish(entry.id, Progress::Ignored);
        }
        mode != LimitMode::Off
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
}
