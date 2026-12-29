use super::QuotaOps;
use notchling_engine::delegate::options::Tool;
use notchling_engine::limits::sources::ProviderSource;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

pub const STALE_REFRESH_COOLDOWN_SECS: f64 = 30.0 * 60.0;

#[derive(Default)]
struct State {
    last: HashMap<(&'static str, String), f64>,
    in_flight: HashSet<(&'static str, String)>,
}

#[derive(Default)]
pub(crate) struct StaleRefresh {
    state: Mutex<State>,
}

impl StaleRefresh {
    pub(crate) fn take_due(
        &self,
        tool: Tool,
        source: &dyn ProviderSource,
        now: f64,
    ) -> Vec<String> {
        if !source.can_refresh_inactive() {
            return Vec::new();
        }
        let active = source.active_id();
        let accounts = source.accounts();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let mut due = Vec::new();
        for account in accounts {
            if active.as_deref() == Some(account.id.as_str()) {
                continue;
            }
            let key = (tool.raw(), account.id.clone());
            if state.in_flight.contains(&key) {
                continue;
            }
            if state
                .last
                .get(&key)
                .is_some_and(|at| now - at < STALE_REFRESH_COOLDOWN_SECS)
            {
                continue;
            }
            state.last.insert(key.clone(), now);
            state.in_flight.insert(key);
            due.push(account.id);
        }
        due
    }

    pub(crate) fn finish(&self, tool: Tool, id: &str) {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .in_flight
            .remove(&(tool.raw(), id.to_string()));
    }
}

impl QuotaOps {
    pub(crate) fn request_stale_refresh(&self, tool: Tool, now: f64) -> usize {
        let Some(provider) = self.source(tool) else {
            return 0;
        };
        let ids = self
            .stale_refresh
            .take_due(tool, provider.source.as_ref(), now);
        let count = ids.len();
        for id in ids {
            let source = provider.source.clone();
            let tracker = self.stale_refresh.clone();
            let target = id.clone();
            let spawned = std::thread::Builder::new()
                .name("limits-stale-refresh".into())
                .spawn(move || {
                    if source.refresh_check(&target).is_ok() {
                        let _ = source.refresh_inactive(&target);
                    }
                    tracker.finish(tool, &target);
                });
            if spawned.is_err() {
                self.stale_refresh.finish(tool, &id);
            }
        }
        count
    }
}
