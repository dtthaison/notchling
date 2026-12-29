use super::stale_refresh::{StaleRefresh, STALE_REFRESH_COOLDOWN_SECS};
use super::QuotaOps;
use notchling_engine::delegate::options::Tool;
use notchling_engine::limits::report::UsageReport;
use notchling_engine::limits::sources::{ProviderAccountInfo, ProviderSource};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

struct FakeRefreshSource {
    can_refresh: bool,
    active: Option<String>,
    accounts: Vec<ProviderAccountInfo>,
    fail_check: HashSetString,
    fail_refresh: HashSetString,
    checks: Arc<Mutex<Vec<String>>>,
    refreshes: Arc<Mutex<Vec<String>>>,
    done: Option<mpsc::Sender<String>>,
    gate: Option<Arc<AtomicBool>>,
}

type HashSetString = std::collections::HashSet<String>;

impl FakeRefreshSource {
    fn new(can_refresh: bool, active: Option<&str>, ids: &[&str]) -> Arc<FakeRefreshSource> {
        Arc::new(FakeRefreshSource {
            can_refresh,
            active: active.map(str::to_string),
            accounts: ids
                .iter()
                .map(|id| ProviderAccountInfo {
                    id: (*id).to_string(),
                    email: format!("{id}@example.invalid"),
                    needs_login: false,
                    switchable: true,
                })
                .collect(),
            fail_check: HashSetString::new(),
            fail_refresh: HashSetString::new(),
            checks: Arc::new(Mutex::new(Vec::new())),
            refreshes: Arc::new(Mutex::new(Vec::new())),
            done: None,
            gate: None,
        })
    }

    fn with_fail_check(mut self: Arc<Self>, id: &str) -> Arc<Self> {
        Arc::get_mut(&mut self)
            .expect("unique")
            .fail_check
            .insert(id.to_string());
        self
    }

    fn with_fail_refresh(mut self: Arc<Self>, id: &str) -> Arc<Self> {
        Arc::get_mut(&mut self)
            .expect("unique")
            .fail_refresh
            .insert(id.to_string());
        self
    }

    fn with_done(mut self: Arc<Self>, tx: mpsc::Sender<String>) -> Arc<Self> {
        Arc::get_mut(&mut self).expect("unique").done = Some(tx);
        self
    }

    fn with_gate(mut self: Arc<Self>, gate: Arc<AtomicBool>) -> Arc<Self> {
        Arc::get_mut(&mut self).expect("unique").gate = Some(gate);
        self
    }
}

impl ProviderSource for FakeRefreshSource {
    fn sync_usage(&self) {}

    fn accounts(&self) -> Vec<ProviderAccountInfo> {
        self.accounts.clone()
    }

    fn active_id(&self) -> Option<String> {
        self.active.clone()
    }

    fn usage_report(&self, _id: &str) -> Option<UsageReport> {
        None
    }

    fn switch_to(&self, _id: &str) -> Result<(), String> {
        Ok(())
    }

    fn can_refresh_inactive(&self) -> bool {
        self.can_refresh
    }

    fn refresh_check(&self, id: &str) -> Result<(), &'static str> {
        self.checks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(id.to_string());
        if self.fail_check.contains(id) {
            if let Some(tx) = &self.done {
                let _ = tx.send(id.to_string());
            }
            return Err("in_use");
        }
        Ok(())
    }

    fn refresh_inactive(&self, id: &str) -> Result<(), &'static str> {
        if let Some(gate) = &self.gate {
            gate.store(true, Ordering::SeqCst);
        }
        self.refreshes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(id.to_string());
        let res = if self.fail_refresh.contains(id) {
            Err("network")
        } else {
            Ok(())
        };
        if let Some(tx) = &self.done {
            let _ = tx.send(id.to_string());
        }
        res
    }
}

#[test]
fn stale_refresh_skips_providers_without_refresh_capability() {
    let source = FakeRefreshSource::new(false, Some("a1"), &["a1", "a2"]);
    let tracker = StaleRefresh::default();
    let due = tracker.take_due(Tool::Codex, source.as_ref(), 1_000.0);
    assert!(due.is_empty());
}

#[test]
fn stale_refresh_asks_only_inactive_accounts_once_per_30_minutes() {
    let source = FakeRefreshSource::new(true, Some("a1"), &["a1", "a2"]);
    let tracker = StaleRefresh::default();
    let first = tracker.take_due(Tool::Agy, source.as_ref(), 1_000.0);
    assert_eq!(first, vec!["a2".to_string()]);
    assert!(tracker
        .take_due(Tool::Agy, source.as_ref(), 1_001.0)
        .is_empty());
    tracker.finish(Tool::Agy, "a2");
    assert!(tracker
        .take_due(
            Tool::Agy,
            source.as_ref(),
            1_000.0 + STALE_REFRESH_COOLDOWN_SECS - 1.0
        )
        .is_empty());
    let again = tracker.take_due(
        Tool::Agy,
        source.as_ref(),
        1_000.0 + STALE_REFRESH_COOLDOWN_SECS,
    );
    assert_eq!(again, vec!["a2".to_string()]);
}

#[test]
fn stale_refresh_runs_in_background_and_respects_cooldown_on_failure() {
    let (tx, rx) = mpsc::channel();
    let started = Arc::new(AtomicBool::new(false));
    let source = FakeRefreshSource::new(true, Some("a1"), &["a1", "a2", "a3"])
        .with_fail_check("a2")
        .with_fail_refresh("a3")
        .with_done(tx)
        .with_gate(started);
    let ops = QuotaOps::default();
    ops.register(Tool::Agy, source.clone());
    assert_eq!(ops.request_stale_refresh(Tool::Agy, 5_000.0), 2);
    let mut done = vec![
        rx.recv_timeout(Duration::from_secs(5)).expect("first"),
        rx.recv_timeout(Duration::from_secs(5)).expect("second"),
    ];
    done.sort();
    assert_eq!(done, vec!["a2".to_string(), "a3".to_string()]);
    assert_eq!(
        *source.refreshes.lock().unwrap_or_else(|e| e.into_inner()),
        vec!["a3".to_string()]
    );
    assert_eq!(
        ops.request_stale_refresh(Tool::Agy, 5_000.0 + STALE_REFRESH_COOLDOWN_SECS - 1.0),
        0
    );
    assert_eq!(
        ops.request_stale_refresh(Tool::Agy, 5_000.0 + STALE_REFRESH_COOLDOWN_SECS),
        2
    );
    let _ = rx.recv_timeout(Duration::from_secs(5)).expect("retry 1");
    let _ = rx.recv_timeout(Duration::from_secs(5)).expect("retry 2");
}
