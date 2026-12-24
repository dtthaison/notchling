use super::login::{self, EMAIL_ID_PREFIX};
use super::quota;
use crate::accounts::book::{self, Saved};
use crate::accounts::chunked::{self, Checked, Plain};
use crate::accounts::generic_password::{plan_write, Keychain, KeychainError};
use crate::accounts::procs::{Apps, Procs};
use crate::delegate::quota::{self as delegate_quota, Quota};
use crate::docfile::DocFile;
use crate::providers::usage::{GroupedUsage, UsageReport};
use crate::providers::SwitchWhy;
use crate::providers::{
    AccountError, AccountProvider, AddProgress, AddStarted, Capabilities, Confirmation, HttpClient,
    LimitsNote, ProviderAccount, ProviderId, ProviderState, RefreshDone, RefreshFailure,
};
use notchling_events::kinds::choices::Provider;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

pub const SERVICE: &str = "Notchling Antigravity";
pub const LIVE_SERVICE: &str = "gemini";
pub const LIVE_ACCOUNT: &str = "antigravity";
pub const BUNDLE_IDS: [&str; 2] = ["com.google.antigravity", "com.google.antigravity-ide"];

#[path = "store_add.rs"]
mod add;

#[path = "refresh.rs"]
pub mod refresh;

#[path = "store_delegate.rs"]
pub mod delegate;
use super::cli_usage::RefreshError;

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

#[derive(Clone)]
pub struct AntigravityDeps {
    pub keychain: Arc<dyn Keychain>,
    pub http: Arc<dyn HttpClient>,
    pub procs: Arc<dyn Procs>,
    pub apps: Arc<dyn Apps>,
    pub clock: Clock,
}

#[derive(Clone, Debug)]
pub struct AntigravityPaths {
    pub token_file: PathBuf,
    pub hub_dir: PathBuf,
    pub apps_dir: PathBuf,
    pub state_dir: PathBuf,
    pub data_dir: PathBuf,
}

impl AntigravityPaths {
    fn book(&self) -> DocFile {
        DocFile::new(
            &self.data_dir,
            book::ANTIGRAVITY_DOC,
            self.state_dir.join("antigravity.json"),
        )
    }
}

pub const USAGE_DOC: &str = "accounts/antigravity-usage";
pub const FOLLOW_UP_EVERY: f64 = 5.0;
pub const FOLLOW_UP_FOR: f64 = 90.0;
pub const READ_BEFORE_LEAVING: std::time::Duration = std::time::Duration::from_secs(8);

struct FollowUp {
    seq: u64,
    id: String,
    next: f64,
    until: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Refreshed {
    Answered,
    Unreachable,
}

#[derive(Default)]
struct Inner {
    accounts: Vec<Saved>,
    active: Option<String>,
    usage: HashMap<String, GroupedUsage>,
    unanswered: Option<String>,
    busy: bool,
    adding: bool,
    added: Option<String>,
    before_add: Option<String>,
    last_saved: Option<String>,
    follow_up: Option<FollowUp>,
    armed: u64,
    left_at: HashMap<String, f64>,
    refreshing: Option<refresh::Refreshing>,
    last_refresh: HashMap<String, f64>,
    refresh_off: Option<RefreshError>,
    delegated: HashMap<String, delegate::Claim>,
}

pub struct AntigravityStore {
    deps: AntigravityDeps,
    paths: AntigravityPaths,
    inner: Mutex<Inner>,
    op: Mutex<()>,
    gate: Mutex<()>,
    refresh: refresh::RefreshParts,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl AntigravityStore {
    pub fn new(deps: AntigravityDeps, paths: AntigravityPaths) -> AntigravityStore {
        let accounts = book::read_accounts(&paths.book());
        let usage = crate::store::doc(&paths.data_dir, USAGE_DOC)
            .ok()
            .flatten()
            .map(|text| usage_from_json(&text))
            .unwrap_or_default();
        AntigravityStore {
            deps,
            paths,
            inner: Mutex::new(Inner {
                accounts,
                usage,
                ..Inner::default()
            }),
            op: Mutex::new(()),
            gate: Mutex::new(()),
            refresh: refresh::RefreshParts::system(),
        }
    }

    fn book(&self) -> DocFile {
        self.paths.book()
    }

    fn keep_usage(&self, usage: &HashMap<String, GroupedUsage>) {
        let text = usage_to_json(usage);
        if let Err(e) = crate::store::put_doc(&self.paths.data_dir, USAGE_DOC, &text) {
            eprintln!("antigravity: the limits read aren't kept ({e})");
        }
    }

    fn forget_usage(&self, id: &str) {
        let mut inner = lock(&self.inner);
        if inner.usage.remove(id).is_some() {
            self.keep_usage(&inner.usage);
        }
    }

    fn write_quota(&self, id: &str) {
        let now = (self.deps.clock)();
        let Some(usage) = lock(&self.inner)
            .usage
            .get(id)
            .and_then(|u| u.projected(now))
        else {
            delegate_quota::clear(&self.paths.state_dir, "antigravity");
            return;
        };
        let report = UsageReport::from(&usage);
        delegate_quota::save(
            &self.paths.state_dir,
            "antigravity",
            &Quota::of(usage.fetched, true, Some(&report), None),
        );
    }

    fn save_book(&self, accounts: &[Saved]) {
        book::write_accounts(&self.book(), accounts);
    }

    pub fn is_running(&self) -> bool {
        BUNDLE_IDS.iter().any(|b| self.deps.apps.is_running(b))
    }

    pub fn idle_for_auto_switch(&self) -> bool {
        self.stop_refresh_and_wait();
        if self.is_running() {
            return false;
        }
        let Some(ps) = self.deps.procs.capture(
            "/bin/ps",
            &["-axo", "command="],
            std::time::Duration::from_secs(10),
        ) else {
            return false;
        };
        !agy_running(&ps)
    }

    pub fn switch_in_background(&self, id: &str) -> Result<(), AccountError> {
        let _op = lock(&self.op);
        lock(&self.inner).busy = true;
        let result = self.switch_locked(id, false);
        lock(&self.inner).busy = false;
        if result.is_ok() {
            self.refresh_after_switch(id);
        }
        result
    }

    fn refresh_after_switch(&self, id: &str) {
        let now = (self.deps.clock)();
        let outcome = self.refresh_usage(Some(id.to_string()));
        let mut inner = lock(&self.inner);
        inner.armed += 1;
        let seq = inner.armed;
        inner.follow_up = (outcome == Refreshed::Unreachable).then(|| FollowUp {
            seq,
            id: id.to_string(),
            next: now + FOLLOW_UP_EVERY,
            until: now + FOLLOW_UP_FOR,
        });
    }

    pub(super) fn follow_up_due(&self, now: f64) -> Option<(String, u64)> {
        let mut guard = lock(&self.inner);
        let inner = &mut *guard;
        let follow = inner.follow_up.as_mut()?;
        if now > follow.until || inner.active.as_deref() != Some(follow.id.as_str()) {
            inner.follow_up = None;
            return None;
        }
        if now < follow.next {
            return None;
        }
        follow.next = now + FOLLOW_UP_EVERY;
        Some((follow.id.clone(), follow.seq))
    }

    fn follow_up_current(&self, id: &str, seq: u64) -> bool {
        let inner = lock(&self.inner);
        inner.active.as_deref() == Some(id)
            && inner.follow_up.as_ref().is_some_and(|f| f.seq == seq)
    }

    pub(super) fn follow_up_run(&self, id: &str, seq: u64) {
        let Ok(_op) = self.op.try_lock() else {
            return;
        };
        if !self.follow_up_current(id, seq) {
            return;
        }
        if self.refresh_usage(Some(id.to_string())) == Refreshed::Answered
            && self.follow_up_current(id, seq)
        {
            lock(&self.inner).follow_up = None;
        }
    }

    fn read_token_file(&self) -> Result<Option<String>, KeychainError> {
        match std::fs::read(&self.paths.token_file) {
            Ok(data) if data.is_empty() => Ok(None),
            Ok(data) => String::from_utf8(data)
                .map(Some)
                .map_err(|_| KeychainError::Damaged),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(KeychainError::Run(e.to_string())),
        }
    }

    pub(super) fn read_login_checked(&self) -> Result<Option<String>, KeychainError> {
        match self.deps.keychain.read_checked(LIVE_SERVICE, LIVE_ACCOUNT) {
            Ok(Some(raw)) => match login::decode_keyring(&raw) {
                Some(json) => Ok(Some(json)),
                None => self.read_token_file(),
            },
            Ok(None) => self.read_token_file(),
            Err(e) => Err(e),
        }
    }

    fn read_login(&self) -> Option<String> {
        self.read_login_checked().ok().flatten()
    }

    fn write_login(&self, login: &str) -> Result<(), AccountError> {
        if let Err(e) =
            self.deps
                .keychain
                .write(LIVE_SERVICE, LIVE_ACCOUNT, &login::encode_keyring(login))
        {
            return Err(AccountError::new(&format!(
                "Couldn't update Antigravity's saved login: {e}."
            )));
        }
        if !login::has_id_token(login) {
            let _ = std::fs::remove_file(&self.paths.token_file);
            return Ok(());
        }
        let failed = || AccountError::new("Couldn't update Antigravity's login file.");
        if let Some(dir) = self.paths.token_file.parent() {
            std::fs::create_dir_all(dir).map_err(|_| failed())?;
        }
        notchling_platform::files::write_private(&self.paths.token_file, login.as_bytes())
            .map_err(|_| failed())
    }

    fn sign_out(&self) {
        let _ = self.deps.keychain.delete(LIVE_SERVICE, LIVE_ACCOUNT);
        let _ = std::fs::remove_file(&self.paths.token_file);
    }

    fn quit_apps(&self) -> Result<Vec<String>, AccountError> {
        let mut quit: Vec<String> = vec![];
        for bundle in BUNDLE_IDS {
            match self.deps.apps.quit(bundle) {
                Ok(true) => quit.push(bundle.to_string()),
                Ok(false) => {}
                Err(_) => {
                    self.open_apps(&quit);
                    return Err(AccountError::new(
                        "Antigravity didn't quit, so the account wasn't changed. Quit it and try again.",
                    ));
                }
            }
        }
        quit.sort();
        Ok(quit)
    }

    fn open_apps(&self, bundles: &[String]) {
        for bundle in bundles {
            self.deps.apps.open(bundle);
        }
    }

    pub(super) fn capture_checked(&self) -> Result<Option<String>, KeychainError> {
        let Some(login) = self.read_login_checked()? else {
            let now = (self.deps.clock)();
            lock(&self.inner).set_active(None, now);
            return Ok(None);
        };
        let Some(account) = self.resolve(&login) else {
            return Ok(None);
        };
        let unchanged = lock(&self.inner).last_saved.as_deref() == Some(login.as_str());
        let saved = unchanged || self.save_copy(&account.id, &login).is_ok();
        let mut inner = lock(&self.inner);
        if saved {
            self.record(&mut inner, &account, login);
        }
        inner.set_active(Some(account.id.clone()), (self.deps.clock)());
        Ok(Some(account.id))
    }

    fn capture(&self) -> Option<String> {
        match self.capture_checked() {
            Ok(active) => active,
            Err(_) => lock(&self.inner).active.clone(),
        }
    }

    fn saved_copy(&self, id: &str) -> Result<Option<String>, KeychainError> {
        chunked::read(&Checked(self.deps.keychain.as_ref()), SERVICE, id)
    }

    fn save_copy(&self, id: &str, login: &str) -> Result<(), KeychainError> {
        chunked::write(&Plain(self.deps.keychain.as_ref()), SERVICE, id, login)
    }

    fn live_is_saved(&self, active: Option<&str>, refusal: &str) -> Result<(), AccountError> {
        let current = match self.read_login_checked() {
            Ok(Some(current)) => current,
            Ok(None) => return Ok(()),
            Err(_) => return Err(AccountError::new(refusal)),
        };
        match active.map(|id| self.saved_copy(id)) {
            Some(Ok(Some(saved))) if saved == current => Ok(()),
            _ => Err(AccountError::new(refusal)),
        }
    }

    fn sync_locked(&self) {
        self.capture();
        let active = lock(&self.inner).active.clone();
        if self.refresh_usage(active) == Refreshed::Answered {
            lock(&self.inner).follow_up = None;
        }
    }

    fn refresh_usage(&self, active: Option<String>) -> Refreshed {
        let email = active.as_ref().and_then(|id| {
            lock(&self.inner)
                .accounts
                .iter()
                .find(|a| &a.id == id)
                .map(|a| a.email.clone())
        });
        let now = (self.deps.clock)();
        let Some(id) = active else {
            delegate_quota::save(
                &self.paths.state_dir,
                "antigravity",
                &Quota::of(now, false, None, None),
            );
            return Refreshed::Answered;
        };
        let known = self.others_of(&id);
        let reading = quota::fetch_reading(
            self.deps.procs.as_ref(),
            self.deps.http.as_ref(),
            &self.paths.hub_dir,
            quota::Ask {
                expected_email: email.as_deref(),
                known: &known,
                now,
            },
        );
        self.keep_others(&id, reading.others);
        let snapshot = match reading.fetch {
            quota::Fetch::Got(snapshot) => snapshot,
            quota::Fetch::Foreign => {
                lock(&self.inner).unanswered = None;
                self.forget_usage(&id);
                self.write_quota(&id);
                return Refreshed::Answered;
            }
            quota::Fetch::Unreachable => {
                lock(&self.inner).unanswered = Some(id.clone());
                self.write_quota(&id);
                return Refreshed::Unreachable;
            }
        };
        self.keep_snapshot(&id, snapshot);
        Refreshed::Answered
    }

    fn keep_snapshot(&self, id: &str, snapshot: quota::Snapshot) {
        lock(&self.inner)
            .unanswered
            .take_if(|unanswered| unanswered.as_str() == id);
        if let Some(usage) = snapshot.usage {
            let mut inner = lock(&self.inner);
            inner.usage.insert(id.to_string(), usage);
            self.keep_usage(&inner.usage);
        }
        let mut inner = lock(&self.inner);
        if let Some(plan) = snapshot.plan {
            if let Some(a) = inner.accounts.iter_mut().find(|a| a.id == id) {
                a.plan = Some(plan);
                let accounts = inner.accounts.clone();
                self.save_book(&accounts);
            }
        }
        drop(inner);
        self.write_quota(id);
    }

    fn read_before_leaving(&self, id: &str) {
        let Some(email) = lock(&self.inner)
            .accounts
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.email.clone())
        else {
            return;
        };
        let procs = self.deps.procs.clone();
        let http = self.deps.http.clone();
        let hub_dir = self.paths.hub_dir.clone();
        let now = (self.deps.clock)();
        let known = self.others_of(id);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(quota::fetch_reading(
                procs.as_ref(),
                http.as_ref(),
                &hub_dir,
                quota::Ask {
                    expected_email: Some(&email),
                    known: &known,
                    now,
                },
            ));
        });
        let Ok(reading) = rx.recv_timeout(READ_BEFORE_LEAVING) else {
            return;
        };
        self.keep_others(id, reading.others);
        if let quota::Fetch::Got(snapshot) = reading.fetch {
            self.keep_snapshot(id, snapshot);
        }
    }

    fn others_of(&self, id: &str) -> Vec<String> {
        lock(&self.inner)
            .accounts
            .iter()
            .filter(|a| a.id != id && !a.email.is_empty())
            .map(|a| a.email.clone())
            .collect()
    }

    fn keep_others(&self, id: &str, others: Vec<(String, quota::Snapshot)>) {
        if others.is_empty() {
            return;
        }
        let mut inner = lock(&self.inner);
        let (mut usage_changed, mut book_changed) = (false, false);
        for (email, snapshot) in others {
            let Some(account) = inner
                .accounts
                .iter_mut()
                .find(|a| a.id != id && a.email.eq_ignore_ascii_case(&email))
            else {
                continue;
            };
            let owner = account.id.clone();
            if let Some(plan) = snapshot.plan {
                book_changed |= account.plan.as_deref() != Some(plan.as_str());
                account.plan = Some(plan);
            }
            if let Some(usage) = snapshot.usage {
                inner.usage.insert(owner, usage);
                usage_changed = true;
            }
        }
        if book_changed {
            self.save_book(&inner.accounts);
        }
        if usage_changed {
            self.keep_usage(&inner.usage);
        }
    }

    fn fits_live_item(login: &str) -> Result<(), AccountError> {
        plan_write(LIVE_SERVICE, LIVE_ACCOUNT, &login::encode_keyring(login))
            .map(|_| ())
            .map_err(|e| {
                AccountError::new(&format!(
                    "This Antigravity login is too long for Notchling to put back in Antigravity's Keychain item, so nothing changed ({e})."
                ))
            })
    }

    fn switch_locked(&self, id: &str, open_closed: bool) -> Result<(), AccountError> {
        self.stop_refresh_and_wait();
        let active = self.capture();
        if active.as_deref() == Some(id) {
            return Ok(());
        }
        if lock(&self.inner).delegated.contains_key(id) {
            return Err(AccountError::busy(
                "A delegated job runs on this Antigravity account, so it wasn't switched to.",
            ));
        }
        if let Some(leaving) = active.as_deref() {
            self.read_before_leaving(leaving);
        }
        self.live_is_saved(
            active.as_deref(),
            "Couldn't save the current Antigravity login, so the account wasn't changed.",
        )?;
        let login = self
            .saved_copy(id)
            .map_err(|e| {
                AccountError::new(&format!(
                    "Couldn't read the saved login for this account, so nothing changed: {e}."
                ))
            })?
            .ok_or_else(|| {
                AccountError::new("Notchling has no saved login for this account. Add it again.")
            })?;
        Self::fits_live_item(&login)?;
        let mut reopen: Vec<String> = vec![];
        let result = self.quit_apps().and_then(|quit| {
            reopen = quit;
            self.write_login(&login)
        });
        if result.is_ok() {
            let mut inner = lock(&self.inner);
            inner.last_saved = Some(login);
            inner.set_active(Some(id.to_string()), (self.deps.clock)());
        }
        let active_now = lock(&self.inner).active.clone();
        if (open_closed && active_now.as_deref() != Some(id)) || !reopen.is_empty() {
            let open = if reopen.is_empty() {
                vec![BUNDLE_IDS[0].to_string()]
            } else {
                reopen
            };
            self.open_apps(&open);
        }
        result
    }
}

impl AccountProvider for AntigravityStore {
    fn id(&self) -> ProviderId {
        ProviderId::new(ProviderId::ANTIGRAVITY)
    }

    fn title(&self) -> &'static str {
        "Antigravity"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::ADD_ACCOUNT
            .with(Capabilities::RESTARTS_APP)
            .with(Capabilities::USAGE)
            .with(Capabilities::REFRESH_INACTIVE)
    }

    fn is_available(&self) -> bool {
        !lock(&self.inner).accounts.is_empty()
            || self.paths.token_file.exists()
            || self.paths.apps_dir.join("Antigravity.app").exists()
    }

    fn state(&self) -> ProviderState {
        let inner = lock(&self.inner);
        ProviderState {
            accounts: inner
                .accounts
                .iter()
                .map(|a| ProviderAccount::new(&a.id, &a.email, a.plan.as_deref()))
                .collect(),
            active_id: inner.active.clone(),
            busy: inner.busy,
            adding: inner.adding,
            sign_in_url: None,
            unlisted_active_title: None,
        }
    }

    fn sync(&self, _force: bool) {
        let _op = lock(&self.op);
        self.sync_locked();
    }

    fn follow_up(&self) {
        if let Some((id, seq)) = self.follow_up_due((self.deps.clock)()) {
            self.follow_up_run(&id, seq);
        }
    }

    fn usage_report(&self, account: &str) -> Option<UsageReport> {
        let now = (self.deps.clock)();
        lock(&self.inner)
            .usage
            .get(account)
            .and_then(|u| u.projected(now))
            .map(|u| UsageReport::from(&u))
    }

    fn refresh_check(&self, id: &str) -> Result<(), &'static str> {
        self.refresh_refusal(id).map_err(RefreshError::code)
    }

    fn refresh_inactive(&self, id: &str) -> Result<RefreshDone, RefreshFailure> {
        self.refresh_inactive_now(id)
    }

    fn stop_refresh(&self) {
        self.stop_refresh_and_wait();
    }

    fn limits_note(&self, id: &str) -> Option<LimitsNote> {
        let inner = lock(&self.inner);
        let asked = inner.active.as_deref() == Some(id) && inner.unanswered.as_deref() == Some(id);
        asked.then_some(LimitsNote::NoAnswerWhileClosed)
    }

    fn logged_as(&self) -> Option<Provider> {
        Some(Provider::Agy)
    }

    fn switch_for(&self, id: &str, _why: &SwitchWhy) -> Result<(), AccountError> {
        let _op = lock(&self.op);
        lock(&self.inner).busy = true;
        let result = self.switch_locked(id, true);
        lock(&self.inner).busy = false;
        if result.is_ok() {
            self.refresh_after_switch(id);
        }
        result
    }

    fn begin_add(&self) -> Result<AddStarted, AccountError> {
        let _op = lock(&self.op);
        lock(&self.inner).busy = true;
        let result = self.begin_add_locked();
        lock(&self.inner).busy = false;
        result.map(|()| AddStarted::default())
    }

    fn poll_add(&self) -> AddProgress {
        let _op = lock(&self.op);
        self.poll_add_locked()
    }

    fn cancel_add(&self) {
        let _op = lock(&self.op);
        let Some(Some(previous)) = self.end_add() else {
            return;
        };
        if !matches!(self.read_login_checked(), Ok(None)) {
            return;
        }
        lock(&self.inner).busy = true;
        let result = self.switch_locked(&previous, true);
        lock(&self.inner).busy = false;
        if result.is_ok() {
            self.refresh_after_switch(&previous);
        }
    }

    fn abandon_add(&self) -> Option<String> {
        self.end_add().flatten().map(|_| {
            "Antigravity was left at its sign-in screen. Sign in there, or turn accounts on and switch to an account to put its login back.".to_string()
        })
    }

    fn added_account(&self) -> Option<Option<String>> {
        Some(lock(&self.inner).added.clone())
    }

    fn remove(&self, id: &str) -> Result<(), AccountError> {
        let _op = lock(&self.op);
        if lock(&self.inner).delegated.contains_key(id) {
            return Err(AccountError::busy(
                crate::words::delegate::antigravity_remove_busy(),
            ));
        }
        self.stop_refresh_and_wait();
        let last_saved = lock(&self.inner).last_saved.clone();
        if last_saved
            .and_then(|login| self.resolve(&login))
            .is_some_and(|account| account.id == id)
        {
            lock(&self.inner).last_saved = None;
        }
        chunked::delete(&Checked(self.deps.keychain.as_ref()), SERVICE, id)
            .map_err(|e| AccountError::new(&e.to_string()))?;
        let mut inner = lock(&self.inner);
        inner.accounts.retain(|a| a.id != id);
        if inner.usage.remove(id).is_some() {
            self.keep_usage(&inner.usage);
        }
        let accounts = inner.accounts.clone();
        self.save_book(&accounts);
        let _ = crate::organizations::Organizations::new(&self.paths.data_dir)
            .forget(crate::organizations::Kind::Antigravity, id);
        Ok(())
    }

    fn switch_confirmation(&self, _id: &str) -> Option<Confirmation> {
        self.is_running().then(|| Confirmation {
            title: "Restart Antigravity?".into(),
            message:
                "Antigravity quits and opens again on the other account. Agents running in it stop."
                    .into(),
            button: "Restart".into(),
        })
    }

    fn switch_failure_title(&self) -> &'static str {
        "Couldn't switch Antigravity accounts"
    }
}

pub fn agy_running(ps: &str) -> bool {
    ps.lines().any(|line| {
        line.split_whitespace()
            .next()
            .is_some_and(|program| program.rsplit('/').next() == Some("agy"))
    })
}

pub fn usage_to_json(usage: &HashMap<String, GroupedUsage>) -> String {
    let map: serde_json::Map<String, serde_json::Value> = usage
        .iter()
        .map(|(id, u)| {
            let groups: Vec<serde_json::Value> = u
                .groups
                .iter()
                .map(|g| {
                    let bars: Vec<serde_json::Value> = g
                        .bars
                        .iter()
                        .map(|(label, w)| {
                            serde_json::json!({
                                "label": label, "percent": w.percent, "resets_at": w.resets_at,
                            })
                        })
                        .collect();
                    serde_json::json!({"name": g.name, "bars": bars})
                })
                .collect();
            let mut entry = serde_json::json!({"fetched": u.fetched, "groups": groups});
            if let Some(source) = &u.source {
                entry["source"] = serde_json::json!(source);
            }
            (id.clone(), entry)
        })
        .collect();
    serde_json::Value::Object(map).to_string()
}

pub fn usage_from_json(text: &str) -> HashMap<String, GroupedUsage> {
    use crate::providers::usage::{GroupedGroup, UsageWindow};
    use serde_json::Value;
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
        return HashMap::new();
    };
    map.into_iter()
        .filter_map(|(id, u)| {
            let groups = u
                .get("groups")?
                .as_array()?
                .iter()
                .filter_map(|g| {
                    let bars = g
                        .get("bars")?
                        .as_array()?
                        .iter()
                        .filter_map(|b| {
                            Some((
                                b.get("label")?.as_str()?.to_owned(),
                                UsageWindow {
                                    projected: false,
                                    percent: b.get("percent")?.as_f64()?,
                                    resets_at: b.get("resets_at").and_then(Value::as_f64),
                                },
                            ))
                        })
                        .collect();
                    Some(GroupedGroup {
                        name: g.get("name")?.as_str()?.to_owned(),
                        bars,
                    })
                })
                .collect();
            let fetched = u.get("fetched")?.as_f64()?;
            let source = u.get("source").and_then(Value::as_str).map(str::to_owned);
            Some((
                id,
                GroupedUsage {
                    groups,
                    fetched,
                    source,
                },
            ))
        })
        .collect()
}
