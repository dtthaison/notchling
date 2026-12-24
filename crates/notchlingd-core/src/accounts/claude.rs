use crate::accounts_ops::AccountsOps;
use crate::limits_sources::ClaudeLimits;
use notchling_engine::accounts::claude::AccountError as StoreError;
use notchling_engine::limits::report::{BarKind, UsageReport as LimitReport};
use notchling_engine::limits::sources::ClaudeSource;
use notchling_engine::providers::usage::{Bar, Group, Kind, UsageReport};
use notchling_engine::providers::{
    AccountError, AccountProvider, AddProgress, AddStarted, Capabilities, ProviderAccount,
    ProviderId, ProviderState, SwitchWhy,
};
use notchling_events::kinds::choices::Provider;
use notchling_locale::accounts as t;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const CANCEL_WAIT: Duration = Duration::from_secs(1);

#[derive(Default)]
struct Add {
    current: Option<(String, String)>,
    added: Option<String>,
}

pub struct ClaudeCodeProvider {
    accounts: Arc<AccountsOps>,
    limits: Arc<ClaudeLimits>,
    add: Mutex<Add>,
    changing: AtomicUsize,
}

struct Changing<'a>(&'a AtomicUsize);

impl Drop for Changing<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn failed(e: StoreError) -> AccountError {
    AccountError::new(&e.0)
}

fn report_of(report: LimitReport) -> UsageReport {
    let kind = |k: BarKind| match k {
        BarKind::Session => Kind::Session,
        BarKind::Week => Kind::Week,
        BarKind::Other => Kind::Other,
    };
    UsageReport {
        groups: report
            .groups
            .into_iter()
            .map(|g| Group {
                name: g.name,
                bars: g
                    .bars
                    .into_iter()
                    .map(|b| Bar {
                        label: b.label,
                        kind: kind(b.kind),
                        percent: b.percent,
                        resets_at: b.resets_at,
                        projected: b.projected,
                    })
                    .collect(),
            })
            .collect(),
        fetched: report.fetched,
    }
}

impl ClaudeCodeProvider {
    pub fn new(accounts: Arc<AccountsOps>, limits: Arc<ClaudeLimits>) -> ClaudeCodeProvider {
        ClaudeCodeProvider {
            accounts,
            limits,
            add: Mutex::new(Add::default()),
            changing: AtomicUsize::new(0),
        }
    }

    fn check(&self) -> Result<(), AccountError> {
        self.accounts
            .flag()
            .check()
            .map_err(|e| AccountError::new(&e.message))
    }

    fn changing(&self) -> Changing<'_> {
        self.changing.fetch_add(1, Ordering::SeqCst);
        Changing(&self.changing)
    }

    fn add(&self) -> MutexGuard<'_, Add> {
        self.add.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn waiting_url(&self, add: &Add) -> Option<String> {
        let (login, url) = add.current.as_ref()?;
        let signins = self.accounts.signins();
        (matches!(signins.outcome(login), Some(None)) && signins.running()).then(|| url.clone())
    }
}

impl AccountProvider for ClaudeCodeProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new(ProviderId::CLAUDE_CODE)
    }

    fn title(&self) -> &'static str {
        "Claude Code"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::ADD_ACCOUNT
            .with(Capabilities::USAGE)
            .with(Capabilities::AUTO_SWITCH)
            .with(Capabilities::COST)
    }

    fn state(&self) -> ProviderState {
        let store = self.accounts.store();
        let snapshot = store.snapshot();
        let lanes = store.lanes();
        let sign_in_url = self.waiting_url(&self.add());
        ProviderState {
            accounts: snapshot
                .accounts
                .into_iter()
                .map(|a| ProviderAccount {
                    switchable: !lanes.iter().any(|l| l.account_id == a.id),
                    id: a.id,
                    email: a.email,
                    plan: Some(a.plan),
                    needs_login: a.needs_login,
                })
                .collect(),
            active_id: snapshot.active,
            busy: self.changing.load(Ordering::SeqCst) > 0,
            adding: self.accounts.signins().running(),
            sign_in_url,
            unlisted_active_title: None,
        }
    }

    fn sync(&self, force: bool) {
        if force {
            self.limits.sync_usage_now();
        } else {
            self.limits.sync_usage();
        }
    }

    fn usage_report(&self, account: &str) -> Option<UsageReport> {
        let usage = self.limits.usage(account)?;
        Some(report_of(LimitReport::from_account(&usage)))
    }

    fn logged_as(&self) -> Option<Provider> {
        None
    }

    fn switch_for(&self, id: &str, why: &SwitchWhy) -> Result<(), AccountError> {
        self.check()?;
        let _changing = self.changing();
        self.accounts
            .store()
            .switch_for(id, why)
            .map(drop)
            .map_err(failed)
    }

    fn begin_add(&self) -> Result<AddStarted, AccountError> {
        self.check()?;
        let mut add = self.add();
        if let Some(url) = self.waiting_url(&add) {
            return Ok(AddStarted {
                sign_in_url: Some(url),
            });
        }
        if self.accounts.signins().running() {
            return Err(AccountError::busy(t::sign_in_under_way()));
        }
        let begun = self
            .accounts
            .add_begin()
            .map_err(|e| AccountError::new(&e.message))?;
        let text = |key: &str| begun[key].as_str().unwrap_or_default().to_string();
        *add = Add {
            current: Some((text("login"), text("url"))),
            added: None,
        };
        Ok(AddStarted {
            sign_in_url: Some(text("url")),
        })
    }

    fn poll_add(&self) -> AddProgress {
        let mut add = self.add();
        let Some((login, url)) = add.current.clone() else {
            return AddProgress::Idle;
        };
        let ended = match self.accounts.signins().outcome(&login) {
            Some(None) => {
                return AddProgress::Waiting {
                    sign_in_url: Some(url),
                }
            }
            ended => ended.flatten().unwrap_or_default(),
        };
        add.current = None;
        match ended["state"].as_str() {
            Some("added") => {
                add.added = ended["account"]["id"].as_str().map(str::to_string);
                AddProgress::Done
            }
            Some("failed") => AddProgress::Failed(AccountError::new(
                ended["error"].as_str().unwrap_or_default(),
            )),
            _ => AddProgress::Cancelled,
        }
    }

    fn cancel_add(&self) {
        let login = self.add().current.as_ref().map(|(login, _)| login.clone());
        if let Some(login) = login {
            let _ = self.accounts.signins().finish(&login, true, CANCEL_WAIT);
        }
    }

    fn abandon_add(&self) -> Option<String> {
        self.cancel_add();
        self.add().current = None;
        None
    }

    fn added_account(&self) -> Option<Option<String>> {
        Some(self.add().added.clone())
    }

    fn remove(&self, id: &str) -> Result<(), AccountError> {
        self.check()?;
        let _changing = self.changing();
        self.accounts.store().remove(id).map(drop).map_err(failed)
    }

    fn switch_failure_title(&self) -> &'static str {
        t::switch_failed_claude()
    }
}

#[cfg(test)]
#[path = "claude_tests.rs"]
mod tests;
