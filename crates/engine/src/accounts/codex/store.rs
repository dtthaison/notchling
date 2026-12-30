use super::live::{auth_path, write_live, LOCK_WAIT};
use super::login::{self, Identity, RunningWork};
use super::standing::standing;
use crate::accounts::book::{self, Saved};
use crate::accounts::chunked::{self, Checked, Plain};
use crate::accounts::generic_password::{Keychain, KeychainError};
use crate::accounts::procs::{Apps, LoginChild, LoginSpawn, Procs};
use crate::delegate::quota::{self, Quota};
use crate::docfile::DocFile;
use crate::providers::usage::{GroupedUsage, Standing, UsageReport};
use crate::providers::SwitchWhy;
use crate::providers::{
    AccountError, AccountProvider, AddProgress, AddStarted, Capabilities, Confirmation, HttpClient,
    HttpRequest, LimitsNote, ProviderAccount, ProviderId, ProviderState, Trust,
};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use notchling_events::kinds::choices::Provider;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

#[path = "delegate.rs"]
pub mod delegate;
#[path = "lane.rs"]
pub mod lane;
#[path = "lane_away.rs"]
pub mod lane_away;
#[path = "lane_pending.rs"]
pub mod lane_pending;
#[path = "lane_record.rs"]
pub mod lane_record;

pub const SERVICE: &str = "Notchling Codex";
pub const APP_BUNDLE_ID: &str = "com.openai.codex";
const USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
const MIN_REFRESH_SECS: f64 = 120.0;
const SIGN_IN_PREFIX: &str = "https://auth.openai.com/";

pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

#[derive(Clone)]
pub struct CodexDeps {
    pub keychain: Arc<dyn Keychain>,
    pub http: Arc<dyn HttpClient>,
    pub procs: Arc<dyn Procs>,
    pub apps: Arc<dyn Apps>,
    pub clock: Clock,
}

#[derive(Clone, Debug)]
pub struct CodexPaths {
    pub home: PathBuf,
    pub state_dir: PathBuf,
    pub data_dir: PathBuf,
}

impl CodexPaths {
    fn book(&self) -> DocFile {
        DocFile::new(
            &self.data_dir,
            book::CODEX_DOC,
            self.state_dir.join("codex.json"),
        )
    }

    fn scratch_root(&self) -> PathBuf {
        self.state_dir.join("codex-login")
    }
}

struct AddFlow {
    child: Box<dyn LoginChild>,
    scratch: PathBuf,
    cancelled: bool,
}

#[derive(Default)]
struct Inner {
    accounts: Vec<Saved>,
    active: Option<String>,
    usage: HashMap<String, GroupedUsage>,
    notes: HashMap<String, LimitsNote>,
    standing: HashMap<String, Standing>,
    fetched: HashMap<String, f64>,
    busy: bool,
    sign_in_url: Option<String>,
    last_saved: Option<Vec<u8>>,
    add: Option<AddFlow>,
    added: Option<String>,
    left_at: HashMap<String, Left>,
    held: Option<String>,
    unsaved: bool,
    unknown_before: Option<f64>,
    unknown_procs: Option<Vec<delegate::Old>>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Left {
    pub(super) at: f64,
    #[serde(default)]
    pub(super) procs: Option<Vec<delegate::Old>>,
    #[serde(default)]
    pub(super) pending: bool,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Moves {
    #[serde(default)]
    held: Option<String>,
    #[serde(default)]
    left: HashMap<String, Left>,
    #[serde(default)]
    unknown_before: Option<f64>,
    #[serde(default)]
    unknown_procs: Option<Vec<delegate::Old>>,
}

const MOVES_FILE: &str = "codex-left.json";

impl Inner {
    fn set_active(&mut self, id: Option<String>, now: f64) -> Option<Option<String>> {
        self.active.clone_from(&id);
        if self.held == id {
            return None;
        }
        let left = std::mem::replace(&mut self.held, id);
        if let Some(previous) = &left {
            self.left_at.insert(
                previous.clone(),
                Left {
                    at: now,
                    procs: None,
                    pending: false,
                },
            );
        }
        Some(left)
    }
}

pub struct CodexStore {
    deps: CodexDeps,
    paths: CodexPaths,
    inner: Mutex<Inner>,
    lanes: Mutex<HashMap<String, lane::ActiveLane>>,
    op: Mutex<()>,
    binary: Mutex<Option<Option<PathBuf>>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl CodexStore {
    pub fn new(deps: CodexDeps, paths: CodexPaths) -> CodexStore {
        let accounts = book::read_accounts(&paths.book());
        let now = (deps.clock)();
        let moves = std::fs::read(paths.state_dir.join(MOVES_FILE))
            .ok()
            .and_then(|data| serde_json::from_slice::<Moves>(&data).ok());
        let mut unsaved = moves.is_none();
        let mut moves = moves.unwrap_or_else(|| Moves {
            unknown_before: Some(now),
            ..Moves::default()
        });
        if moves.held.is_none() && moves.unknown_before.is_none() {
            moves.unknown_before = Some(now);
            unsaved = true;
        }
        for left in moves.left.values_mut().filter(|left| left.pending) {
            *left = Left {
                at: now,
                procs: None,
                pending: false,
            };
            unsaved = true;
        }
        CodexStore {
            deps,
            paths,
            inner: Mutex::new(Inner {
                accounts,
                left_at: moves.left,
                held: moves.held,
                unsaved,
                unknown_before: moves.unknown_before,
                unknown_procs: moves.unknown_procs,
                ..Inner::default()
            }),
            lanes: Mutex::new(HashMap::new()),
            op: Mutex::new(()),
            binary: Mutex::new(None),
        }
    }

    fn now(&self) -> f64 {
        (self.deps.clock)()
    }

    fn codex_binary(&self) -> Option<PathBuf> {
        lock(&self.binary)
            .get_or_insert_with(|| self.deps.procs.find_binary("codex"))
            .clone()
    }

    pub fn running_work(&self) -> RunningWork {
        let ps = self
            .deps
            .procs
            .capture("/bin/ps", &["-axo", "command="], Duration::from_secs(10))
            .unwrap_or_default();
        login::running_work(&ps, self.deps.apps.is_running(APP_BUNDLE_ID))
    }

    #[cfg(test)]
    pub(super) fn lock_op(&self) -> MutexGuard<'_, ()> {
        lock(&self.op)
    }

    fn noted_procs(&self) -> Option<Vec<delegate::Old>> {
        let lane_procs = self.lane_procs();
        self.procs_now().map(|procs| {
            procs
                .iter()
                .filter(|p| {
                    p.codex
                        && !lane_procs
                            .iter()
                            .any(|(pid, start)| p.is_child(*pid, *start))
                })
                .map(delegate::Proc::noted)
                .collect()
        })
    }

    fn note_move(&self, change: Option<Option<String>>, unmanaged: Option<f64>) {
        let Some(left) = change else {
            return;
        };
        let procs = if left.is_some() || unmanaged.is_some() {
            self.noted_procs()
        } else {
            None
        };
        {
            let mut inner = lock(&self.inner);
            if let Some(previous) = left {
                if let Some(entry) = inner.left_at.get_mut(&previous) {
                    entry.procs.clone_from(&procs);
                }
            }
            if let Some(at) = unmanaged {
                inner.unknown_before = Some(at);
                inner.unknown_procs = procs;
            }
        }
        let _ = self.save_moves();
    }

    fn save_moves(&self) -> bool {
        let moves = {
            let inner = lock(&self.inner);
            Moves {
                held: inner.held.clone(),
                left: inner.left_at.clone(),
                unknown_before: inner.unknown_before,
                unknown_procs: inner.unknown_procs.clone(),
            }
        };
        let path = self.paths.state_dir.join(MOVES_FILE);
        let saved = serde_json::to_vec(&moves).is_ok_and(|data| {
            notchling_platform::files::ensure_private_dir(&self.paths.state_dir).is_ok()
                && notchling_platform::files::write_private_no_follow(&path, &data).is_ok()
        });
        lock(&self.inner).unsaved = !saved;
        saved
    }

    fn saved(&self, id: &str) -> Option<Vec<u8>> {
        self.saved_checked(id).ok().flatten()
    }

    fn saved_checked(&self, id: &str) -> Result<Option<Vec<u8>>, KeychainError> {
        let Some(text) = chunked::read(&Checked(self.deps.keychain.as_ref()), SERVICE, id)? else {
            return Ok(None);
        };
        STANDARD
            .decode(text.trim())
            .map(Some)
            .map_err(|_| KeychainError::Damaged)
    }

    fn store(&self, login: &[u8], id: &str) -> Result<(), KeychainError> {
        if self.saved(id).as_deref() == Some(login) {
            return Ok(());
        }
        let keychain = Plain(self.deps.keychain.as_ref());
        chunked::write(&keychain, SERVICE, id, &STANDARD.encode(login))
    }

    fn live_is_saved(&self) -> Result<(), AccountError> {
        let refuse = |why: &str| {
            Err(AccountError::new(&format!(
                "Codex's current login couldn't be saved in the Keychain, so the account wasn't changed ({why})."
            )))
        };
        let live = match std::fs::read(auth_path(&self.paths.home)) {
            Ok(live) => live,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return refuse("auth.json couldn't be read"),
        };
        let Some(who) = login::identity(&live) else {
            return refuse("it names no ChatGPT account");
        };
        match self.saved_checked(&who.id) {
            Ok(Some(saved)) if saved == live => Ok(()),
            Ok(_) => refuse("the saved copy doesn't match it"),
            Err(e) => refuse(&e.to_string()),
        }
    }

    fn save_book(&self, accounts: &[Saved]) {
        book::write_accounts(&self.paths.book(), accounts);
    }

    fn capture(&self) -> Option<Identity> {
        if lock(&self.inner).unsaved {
            let _ = self.save_moves();
        }
        let live = std::fs::read(auth_path(&self.paths.home)).ok();
        let who = live.as_deref().and_then(login::identity);
        let (Some(live), Some(who)) = (live, who) else {
            let now = self.now();
            let change = lock(&self.inner).set_active(None, now);
            self.note_move(change, Some(now));
            return None;
        };
        let unchanged = lock(&self.inner).last_saved.as_deref() == Some(live.as_slice());
        if !unchanged && self.store(&live, &who.id).is_ok() {
            lock(&self.inner).last_saved = Some(live);
        }
        let mut inner = lock(&self.inner);
        let before = inner.accounts.clone();
        match inner.accounts.iter_mut().find(|a| a.id == who.id) {
            Some(a) => {
                a.email = who.email.clone();
                if a.plan.is_none() {
                    a.plan = who.plan.clone();
                }
            }
            None => inner.accounts.push(Saved {
                id: who.id.clone(),
                email: who.email.clone(),
                plan: who.plan.clone(),
                organization: None,
            }),
        }
        let now = self.now();
        let change = inner.set_active(Some(who.id.clone()), now);
        if inner.accounts != before {
            self.save_book(&inner.accounts);
        }
        drop(inner);
        self.note_move(change, Some(now));
        Some(who)
    }

    fn fetch_usage(&self, token: &login::Access) -> Result<Vec<u8>, LimitsNote> {
        let request = HttpRequest {
            method: "GET",
            url: USAGE_URL.to_string(),
            headers: vec![
                ("Authorization".into(), format!("Bearer {}", token.token)),
                ("ChatGPT-Account-Id".into(), token.workspace.clone()),
                ("User-Agent".into(), "Notchling".into()),
            ],
            body: None,
            timeout: Duration::from_secs(10),
            trust: Trust::System,
        };
        let reply = self
            .deps
            .http
            .send(&request)
            .map_err(|_| LimitsNote::NoAnswer)?;
        match reply.status {
            200 => Ok(reply.body),
            401 | 403 => Err(LimitsNote::Refused),
            _ => Err(LimitsNote::NoAnswer),
        }
    }

    fn note_limits(&self, id: &str, note: Option<LimitsNote>) {
        let mut inner = lock(&self.inner);
        match note {
            Some(note) => inner.notes.insert(id.to_owned(), note),
            None => inner.notes.remove(id),
        };
    }

    fn read_limits(&self, force: bool) {
        let (accounts, active) = {
            let inner = lock(&self.inner);
            (inner.accounts.clone(), inner.active.clone())
        };
        for account in accounts {
            let now = self.now();
            if !force {
                if let Some(last) = lock(&self.inner).fetched.get(&account.id) {
                    if now - last < MIN_REFRESH_SECS {
                        continue;
                    }
                }
            }
            let login = if active.as_deref() == Some(account.id.as_str()) {
                std::fs::read(auth_path(&self.paths.home)).ok()
            } else {
                self.spare_login(&account.id)
            };
            if let Some(login) = login {
                self.read_usage(&account.id, &login, now);
            }
        }
    }

    fn spare_login(&self, id: &str) -> Option<Vec<u8>> {
        let note = match self.saved_checked(id) {
            Ok(Some(login)) => return Some(login),
            Ok(None) | Err(KeychainError::Damaged) => LimitsNote::SignedOut,
            Err(_) => LimitsNote::NoKeychain,
        };
        self.note_limits(id, Some(note));
        None
    }

    fn read_usage(&self, id: &str, login: &[u8], now: f64) {
        let Some(access) = login::access(login, now) else {
            let note = if login::ran_out(login, now) {
                LimitsNote::Expired
            } else {
                LimitsNote::SignedOut
            };
            self.note_limits(id, Some(note));
            return;
        };
        let data = match self.fetch_usage(&access) {
            Ok(data) => data,
            Err(note) => {
                self.note_limits(id, Some(note));
                return;
            }
        };
        let readable =
            serde_json::from_slice::<serde_json::Value>(&data).is_ok_and(|v| v.is_object());
        self.note_limits(id, (!readable).then_some(LimitsNote::Unreadable));
        let (plan, usage) = login::usage(&data, now);
        let mut inner = lock(&self.inner);
        inner.fetched.insert(id.to_owned(), now);
        match standing(&data) {
            Some(s) => {
                inner.standing.insert(id.to_owned(), s);
            }
            None => {
                inner.standing.remove(id);
            }
        }
        if let Some(u) = usage {
            inner.usage.insert(id.to_owned(), u);
        }
        if let Some(plan) = plan {
            if let Some(a) = inner.accounts.iter_mut().find(|a| a.id == id) {
                if a.plan.as_ref() != Some(&plan) {
                    a.plan = Some(plan);
                    let accounts = inner.accounts.clone();
                    self.save_book(&accounts);
                }
            }
        }
    }

    fn write_quota(&self) {
        let inner = lock(&self.inner);
        let quota = match inner.active.as_deref() {
            None => Quota::of(self.now(), false, None, None),
            Some(id) => {
                let Some(fetched) = inner.fetched.get(id).copied() else {
                    drop(inner);
                    quota::clear(&self.paths.state_dir, "codex");
                    return;
                };
                let report = inner.usage.get(id).map(UsageReport::from);
                Quota::of(fetched, true, report.as_ref(), inner.standing.get(id))
            }
        };
        drop(inner);
        quota::save(&self.paths.state_dir, "codex", &quota);
    }

    fn finish_add(&self, flow: AddFlow, code: i32) -> AddProgress {
        let AddFlow {
            scratch, cancelled, ..
        } = flow;
        {
            let mut inner = lock(&self.inner);
            inner.sign_in_url = None;
        }
        let result = if cancelled {
            AddProgress::Cancelled
        } else {
            self.save_new_login(&scratch, code)
        };
        let _ = std::fs::remove_dir_all(&scratch);
        if result == AddProgress::Done {
            self.sync(true);
        }
        result
    }

    fn save_new_login(&self, scratch: &std::path::Path, code: i32) -> AddProgress {
        let _op = lock(&self.op);
        let not_finished =
            || AddProgress::Failed(AccountError::new("Codex didn't finish signing in."));
        let data = match std::fs::read(auth_path(scratch)) {
            Ok(d) if code == 0 => d,
            _ => return not_finished(),
        };
        let Some(who) = login::identity(&data) else {
            return not_finished();
        };
        if let Err(e) = self.store(&data, &who.id) {
            return AddProgress::Failed(AccountError::new(&format!(
                "Couldn't save the new Codex login in the Keychain: {e}."
            )));
        }
        let mut inner = lock(&self.inner);
        let mut account = Saved {
            id: who.id,
            email: who.email,
            plan: who.plan,
            organization: None,
        };
        inner.added = Some(account.id.clone());
        match inner.accounts.iter_mut().find(|a| a.id == account.id) {
            Some(existing) => {
                account.organization = existing.organization.take();
                *existing = account;
            }
            None => inner.accounts.push(account),
        }
        let accounts = inner.accounts.clone();
        self.save_book(&accounts);
        AddProgress::Done
    }

    fn scratch_dir(&self) -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        self.paths.scratch_root().join(format!(
            "{}-{}-{nanos}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ))
    }
}

pub fn sign_in_url(output: &str) -> Option<String> {
    let start = output.find(SIGN_IN_PREFIX)?;
    let url: String = output[start..]
        .chars()
        .take_while(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    (url.len() > SIGN_IN_PREFIX.len()).then_some(url)
}

impl AccountProvider for CodexStore {
    fn id(&self) -> ProviderId {
        ProviderId::new(ProviderId::CODEX)
    }

    fn title(&self) -> &'static str {
        "Codex"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::ADD_ACCOUNT
            .with(Capabilities::USAGE)
            .with(Capabilities::AUTO_SWITCH)
    }

    fn is_available(&self) -> bool {
        !lock(&self.inner).accounts.is_empty()
            || auth_path(&self.paths.home).exists()
            || self.codex_binary().is_some()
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
            adding: inner.add.is_some(),
            sign_in_url: inner.sign_in_url.clone(),
            unlisted_active_title: None,
        }
    }

    fn sync(&self, force: bool) {
        let _op = lock(&self.op);
        self.sweep_seats();
        self.capture();
        self.expire_moves();
        self.read_limits(force);
        self.write_quota();
    }

    fn usage_report(&self, account: &str) -> Option<UsageReport> {
        lock(&self.inner).usage.get(account).map(UsageReport::from)
    }

    fn standing(&self, account: &str) -> Option<Standing> {
        lock(&self.inner).standing.get(account).cloned()
    }

    fn limits_note(&self, id: &str) -> Option<LimitsNote> {
        lock(&self.inner).notes.get(id).copied()
    }

    fn logged_as(&self) -> Option<Provider> {
        Some(Provider::Codex)
    }

    fn switch_for(&self, id: &str, _why: &SwitchWhy) -> Result<(), AccountError> {
        let _op = lock(&self.op);
        lock(&self.inner).busy = true;
        let result = self.switch_locked(id);
        let mut inner = lock(&self.inner);
        inner.busy = false;
        inner.fetched.remove(id);
        drop(inner);
        if result.is_ok() {
            self.read_limits(false);
            self.write_quota();
        }
        result
    }

    fn begin_add(&self) -> Result<AddStarted, AccountError> {
        let _op = lock(&self.op);
        {
            let inner = lock(&self.inner);
            if inner.add.is_some() {
                return Ok(AddStarted {
                    sign_in_url: inner.sign_in_url.clone(),
                });
            }
        }
        let codex = self.codex_binary().ok_or_else(|| {
            AccountError::new("Couldn't find the codex command. Install the Codex CLI first.")
        })?;
        let scratch = self.scratch_dir();
        notchling_platform::files::ensure_private_dir(&scratch)
            .map_err(|_| AccountError::new("Couldn't make a folder for the sign-in."))?;
        let spawn = LoginSpawn {
            program: codex,
            args: vec![
                "login".into(),
                "-c".into(),
                "cli_auth_credentials_store=\"file\"".into(),
            ],
            env: vec![("CODEX_HOME".into(), scratch.to_string_lossy().into_owned())],
            log: scratch.join("login.log"),
        };
        let child = match self.deps.procs.spawn_login(&spawn) {
            Ok(child) => child,
            Err(_) => {
                let _ = std::fs::remove_dir_all(&scratch);
                return Err(AccountError::new("Couldn't start codex login."));
            }
        };
        let mut inner = lock(&self.inner);
        inner.add = Some(AddFlow {
            child,
            scratch,
            cancelled: false,
        });
        inner.sign_in_url = None;
        inner.added = None;
        Ok(AddStarted::default())
    }

    fn poll_add(&self) -> AddProgress {
        let mut inner = lock(&self.inner);
        let (output, code) = match inner.add.as_mut() {
            Some(flow) => (flow.child.output(), flow.child.exit_code()),
            None => return AddProgress::Idle,
        };
        if inner.sign_in_url.is_none() {
            inner.sign_in_url = sign_in_url(&output);
        }
        let Some(code) = code else {
            return AddProgress::Waiting {
                sign_in_url: inner.sign_in_url.clone(),
            };
        };
        let Some(flow) = inner.add.take() else {
            return AddProgress::Idle;
        };
        drop(inner);
        self.finish_add(flow, code)
    }

    fn cancel_add(&self) {
        if let Some(flow) = lock(&self.inner).add.as_mut() {
            flow.cancelled = true;
            flow.child.kill();
        }
    }

    fn abandon_add(&self) -> Option<String> {
        let flow = {
            let mut inner = lock(&self.inner);
            inner.sign_in_url = None;
            inner.add.take()
        };
        if let Some(mut flow) = flow {
            flow.child.kill();
            let _ = std::fs::remove_dir_all(&flow.scratch);
        }
        None
    }

    fn added_account(&self) -> Option<Option<String>> {
        Some(lock(&self.inner).added.clone())
    }

    fn remove(&self, id: &str) -> Result<(), AccountError> {
        let _op = lock(&self.op);
        lock(&self.inner)
            .last_saved
            .take_if(|login| login::identity(login).is_some_and(|who| who.id == id));
        chunked::delete(&Checked(self.deps.keychain.as_ref()), SERVICE, id)
            .map_err(|e| AccountError::new(&e.to_string()))?;
        self.forget_seats(id);
        let mut inner = lock(&self.inner);
        inner.accounts.retain(|a| a.id != id);
        inner.usage.remove(id);
        inner.standing.remove(id);
        inner.notes.remove(id);
        inner.fetched.remove(id);
        let accounts = inner.accounts.clone();
        self.save_book(&accounts);
        let _ = crate::organizations::Organizations::new(&self.paths.data_dir)
            .forget(crate::organizations::Kind::Codex, id);
        Ok(())
    }

    fn switch_confirmation(&self, _id: &str) -> Option<Confirmation> {
        let warning = login::switch_warning(&self.running_work())?;
        Some(Confirmation {
            title: "Switch Codex Account?".into(),
            message: warning,
            button: "Switch".into(),
        })
    }

    fn switch_failure_title(&self) -> &'static str {
        "Couldn't switch Codex accounts"
    }
}

impl CodexStore {
    fn switch_locked(&self, id: &str) -> Result<(), AccountError> {
        self.sweep_abandoned_lanes();
        let _seats = self.hold_seats(id).map_err(|e| {
            match e {
                delegate::SeatError::Busy => AccountError::busy("A delegated run is using this account's login, so the account wasn't changed. Try again when it ends."),
                delegate::SeatError::Lock => AccountError::new("Couldn't check whether a delegated run is using this account's login, so the account wasn't changed."),
                delegate::SeatError::Unsupported => AccountError::new(crate::words::delegate::codex_seat_unsupported()),
                delegate::SeatError::Unsaved => AccountError::new("The login a delegated run renewed for this account couldn't be saved in the Keychain, so the account wasn't changed. Unlock the Keychain and try again."),
                delegate::SeatError::Files => AccountError::new("The private login files a delegated run left for this account couldn't be read or removed, so the account wasn't changed."),
            }
        })?;
        self.capture();
        self.live_is_saved()?;
        let login = self
            .saved_checked(id)
            .map_err(|e| {
                AccountError::new(&format!(
                    "Couldn't read the saved login for this account, so nothing changed: {e}."
                ))
            })?
            .ok_or_else(|| {
                AccountError::new("Notchling has no saved login for this account. Add it again.")
            })?;
        let reopen = self.deps.apps.quit(APP_BUNDLE_ID).map_err(|_| {
            AccountError::new(
                "The ChatGPT app didn't quit, so the Codex account wasn't changed. Quit it and try again.",
            )
        })?;
        let result = self.write_and_restart(&login, id);
        if reopen {
            self.deps.apps.open(APP_BUNDLE_ID);
        }
        result
    }

    fn write_and_restart(&self, login: &[u8], id: &str) -> Result<(), AccountError> {
        let (before, change) = {
            let mut inner = lock(&self.inner);
            let before = (
                inner.active.clone(),
                inner.held.clone(),
                inner.left_at.clone(),
            );
            let now = self.now();
            let change = inner.set_active(Some(id.to_string()), now);
            if let Some(Some(previous)) = &change {
                if let Some(entry) = inner.left_at.get_mut(previous) {
                    entry.pending = true;
                }
            }
            (before, change)
        };
        let put_back = |before: (Option<String>, Option<String>, HashMap<String, Left>)| {
            let mut inner = lock(&self.inner);
            (inner.active, inner.held, inner.left_at) = before;
        };
        if change.is_some() && !self.save_moves() {
            put_back(before);
            return Err(AccountError::new(
                "Notchling couldn't record that Codex's login is changing, so the account wasn't changed.",
            ));
        }
        if let Err(e) = write_live(&self.paths.home, login, LOCK_WAIT) {
            put_back(before);
            let _ = self.save_moves();
            return Err(e);
        }
        {
            let mut inner = lock(&self.inner);
            inner.last_saved = Some(login.to_vec());
            let now = self.now();
            if let Some(Some(previous)) = &change {
                if let Some(entry) = inner.left_at.get_mut(previous) {
                    entry.at = now;
                    entry.pending = false;
                }
            }
        }
        self.note_move(change, None);
        if self.running_work().server {
            if let Some(codex) = self.codex_binary() {
                let _ = self.deps.procs.run_null(
                    &codex,
                    &["app-server", "daemon", "restart"],
                    Duration::from_secs(30),
                );
            }
        }
        Ok(())
    }
}
