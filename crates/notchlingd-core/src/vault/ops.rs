use self::release::Who;
pub use self::release::{
    reason_of, was_denied, Looked, ReleaseFor, Released, Still, DENIED, WOULD_ASK,
};
use self::vault_events::{Trail, LOG_DOWN};
use crate::acting_ops::Room;
use crate::consent_ops::{options, retry_of, ConsentOps, Opening};
use crate::inbox_ops::InboxOps;
use crate::late_emit::Events;
use crate::layout::Layout;
use crate::op_group::OpGroup;
pub use crate::switches::{SwitchFlag, VAULT_OFF};
use crate::vault_args::{entry_from, entry_json, text, value_from, AllowFor, Decision};
use crate::vault_caller::{Processes, SystemProcesses};
use crate::vault_wait::{Answered, OffHook, Refused, Waiters};
use notchling_engine::consent::SECRET_REQUEST;
use notchling_engine::inbox::State;
use notchling_engine::vault::list::{self, label};
use notchling_engine::vault::{
    now_iso, system_keychain, valid_name, Kind, PrefillChanges, Unsupported, VaultEntry,
    VaultKeychain, VaultRequest, VaultStore, VaultValue,
};
use notchling_events::kinds::choices::Answerer;
use notchling_events::kinds::secrets::{Approval, EntryAction, RequestResult, SecretResult};
use notchling_local_api::{ops, topics, ApiError, Caller, ClientKind, ErrorCode, OpSpec, Tier};
use serde_json::{json, Map, Value};
use std::cell::Cell;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

pub const APPROVAL_WAIT: Duration = Duration::from_secs(300);
pub const MAX_APPROVALS: usize = 8;
const IDLE_TICK: Duration = Duration::from_secs(30);

const MAX_NAMES: usize = 16;
const MAX_TEXT: usize = 8 * 1024;
const MAX_SHORT: usize = 2 * 1024;

pub const VAULT_OPS: [&str; 11] = [
    ops::VAULT_FIND,
    ops::VAULT_USE,
    ops::VAULT_OPEN,
    ops::VAULT_REQUEST,
    ops::VAULT_LIST,
    ops::VAULT_SAVE,
    ops::VAULT_REMOVE,
    ops::VAULT_APPROVAL_ANSWER,
    ops::VAULT_REQUEST_CANCEL,
    ops::VAULT_PENDING,
    ops::VAULT_ADMIN,
];

#[derive(Clone, Copy, Debug)]
pub struct VaultTiming {
    pub approval_wait: Duration,
    pub slice: Duration,
}

impl Default for VaultTiming {
    fn default() -> Self {
        VaultTiming {
            approval_wait: APPROVAL_WAIT,
            slice: Duration::from_millis(250),
        }
    }
}

pub trait WorkerUse: Send + Sync {
    fn use_secrets(&self, caller: &Caller, args: &Value) -> Option<Result<Value, ApiError>>;
    fn open(&self, caller: &Caller, args: &Value) -> Option<Result<Value, ApiError>>;
}

pub struct VaultOps {
    worker: OnceLock<Arc<dyn WorkerUse>>,
    switch: Arc<SwitchFlag>,
    store: Arc<VaultStore>,
    room: Arc<dyn Room>,
    events: Option<Events>,
    approvals: Arc<Waiters<Answered<Decision>>>,
    consent: OnceLock<Arc<ConsentOps>>,
    timing: VaultTiming,
    processes: Arc<dyn Processes>,
    inbox: Option<Arc<InboxOps>>,
    sessions: Option<TrustedSession>,
    pub(crate) presence: Arc<crate::presence::Presence>,
    admin_grants: std::sync::Mutex<AdminGrants>,
}

type AdminGrants = std::collections::BTreeMap<(String, String), (i64, String)>;

pub type TrustedSession = Arc<dyn Fn(u32) -> Option<String> + Send + Sync>;

fn failed(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::Failed, message)
}

fn said_no(message: &str) -> ApiError {
    ApiError::new(ErrorCode::NeedsApproval, message)
}

fn drifted() -> ApiError {
    ApiError::new(
        ErrorCode::Forbidden,
        "That request no longer matches what you were shown.",
    )
    .with_data(json!({"reason": "needs_consent", "state": "changed"}))
}

impl VaultOps {
    pub fn new(switch: Arc<SwitchFlag>, store: VaultStore, room: Arc<dyn Room>) -> VaultOps {
        let ops = VaultOps {
            worker: OnceLock::new(),
            switch,
            store: Arc::new(store),
            room,
            events: None,
            approvals: Arc::new(Waiters::new("vault-approval-", MAX_APPROVALS)),
            consent: OnceLock::new(),
            timing: VaultTiming::default(),
            processes: Arc::new(SystemProcesses),
            inbox: None,
            sessions: None,
            presence: crate::presence::Presence::new(
                crate::presence::GRACE_MS,
                Arc::new(crate::acting_ops::now_ms),
            ),
            admin_grants: std::sync::Mutex::new(AdminGrants::new()),
        };
        let hook = ops.off_hook();
        ops.switch.subscribe(move |on| {
            if !on {
                hook.run();
            }
        });
        let store = Arc::downgrade(&ops.store);
        let _ = std::thread::Builder::new()
            .name("vault-idle-lock".into())
            .spawn(move || loop {
                std::thread::sleep(IDLE_TICK);
                match store.upgrade() {
                    Some(store) => {
                        store.forget_if_idle(notchling_engine::vault::store::IDLE_LOCK);
                    }
                    None => return,
                }
            });
        ops
    }

    fn off_hook(&self) -> OffHook {
        OffHook {
            store: Arc::downgrade(&self.store),
            approvals: Arc::downgrade(&self.approvals),
        }
    }

    pub fn for_daemon(
        layout: &Layout,
        switch: Arc<SwitchFlag>,
        room: Arc<dyn Room>,
        inbox: Arc<InboxOps>,
        events: Events,
    ) -> VaultOps {
        let keychain: Box<dyn VaultKeychain> = if layout.fixture {
            Box::new(Unsupported(
                "a daemon over a fixture root reads no Keychain",
            ))
        } else {
            system_keychain()
        };
        VaultOps::new(
            switch,
            VaultStore::new(layout.vault_index(), keychain),
            room,
        )
        .with_events(events)
        .with_inbox(inbox)
        .with_sessions(crate::caller_session::trusted_in(
            layout.roots(),
            Arc::new(SystemProcesses),
        ))
    }

    pub fn with_sessions(mut self, sessions: TrustedSession) -> VaultOps {
        self.sessions = Some(sessions);
        self
    }

    fn trusted_session(&self, caller: &Caller) -> Option<String> {
        let pid = caller.pid?;
        self.sessions.as_ref().and_then(|find| find(pid))
    }

    pub fn set_consent(self: &Arc<Self>, consent: &Arc<ConsentOps>) {
        if self.consent.set(consent.clone()).is_err() {
            return;
        }
        consent.register(
            SECRET_REQUEST,
            Arc::new(asks::SecretHandler {
                ops: Arc::downgrade(self),
            }),
        );
        let (room, weak, me) = (
            self.room.clone(),
            Arc::downgrade(consent),
            Arc::downgrade(self),
        );
        self.switch.subscribe(move |on| {
            if !on {
                return;
            }
            let (Some(consent), Some(ops)) = (weak.upgrade(), me.upgrade()) else {
                return;
            };
            let now = consent.now();
            for row in consent.store().open_rows().unwrap_or_default() {
                if row.kind == SECRET_REQUEST && row.state.open() && row.expires_ms > now {
                    room.publish(
                        topics::VAULT,
                        topics::VAULT_REQUEST_PENDING,
                        &ops.request_event(&row),
                    );
                }
            }
        });
    }

    pub fn set_worker(&self, worker: Arc<dyn WorkerUse>) {
        let _ = self.worker.set(worker);
    }

    pub fn with_inbox(mut self, inbox: Arc<InboxOps>) -> VaultOps {
        self.inbox = Some(inbox);
        self
    }

    pub fn with_events(mut self, events: Events) -> VaultOps {
        self.events = Some(events);
        self
    }

    pub fn with_timing(mut self, timing: VaultTiming) -> VaultOps {
        self.timing = timing;
        self
    }

    pub fn with_processes(mut self, processes: Arc<dyn Processes>) -> VaultOps {
        self.processes = processes;
        self
    }

    pub fn is_on(&self) -> bool {
        self.switch.is_on()
    }

    pub fn store(&self) -> &Arc<VaultStore> {
        &self.store
    }

    pub fn off_refusal(&self) -> ApiError {
        self.switch.refusal()
    }

    pub fn skill_names(&self) -> Vec<String> {
        if !self.switch.is_on() {
            return Vec::new();
        }
        self.store
            .entries()
            .map(|entries| notchling_engine::vault::skill::names(&entries))
            .unwrap_or_default()
    }

    pub fn spec(&self, op: &str) -> Option<OpSpec> {
        match op {
            ops::VAULT_FIND => Some(OpSpec::AGENT_READ),
            ops::VAULT_USE | ops::VAULT_OPEN | ops::VAULT_REQUEST => Some(OpSpec::AGENT_ACTS),
            op if VAULT_OPS.contains(&op) => Some(OpSpec::APP),
            _ => None,
        }
    }

    pub fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        if let Some(worker) = self.worker.get() {
            let answer = match op {
                ops::VAULT_USE => worker.use_secrets(caller, args),
                ops::VAULT_OPEN => worker.open(caller, args),
                _ => None,
            };
            if let Some(answer) = answer {
                return answer;
            }
        }
        match op {
            ops::VAULT_REQUEST => return self.request(caller, args),
            ops::VAULT_REQUEST_CANCEL => return self.cancel(caller, args),
            _ => {}
        }
        if !self.switch.is_on() {
            self.off_hook().run();
            return Err(self.switch.refusal());
        }
        match op {
            ops::VAULT_FIND => self.find(args),
            ops::VAULT_USE => self.use_secrets(caller, args, false),
            ops::VAULT_OPEN => self.use_secrets(caller, args, true),
            ops::VAULT_LIST => self.entries().map(|e| json!({"entries": e})),
            ops::VAULT_SAVE => self.save(caller, args),
            ops::VAULT_REMOVE => self.remove(args),
            ops::VAULT_APPROVAL_ANSWER => self.answer(caller, args),
            ops::VAULT_PENDING => Ok(self.pending()),
            ops::VAULT_ADMIN => self.admin_secret(caller, args),
            _ => Err(ApiError::internal(format!("{op} has no handler"))),
        }
    }

    pub fn close(&self) {
        self.approvals.drain();
    }

    fn admin_grants(&self) -> std::sync::MutexGuard<'_, AdminGrants> {
        self.admin_grants.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn entries(&self) -> Result<Vec<VaultEntry>, ApiError> {
        self.store.entries().map_err(|e| failed(e.to_string()))
    }

    fn find(&self, args: &Value) -> Result<Value, ApiError> {
        let query = text(args, "query", MAX_SHORT)?.unwrap_or_default();
        let all = self.entries()?;
        let saved: Vec<String> = all.iter().map(label).collect();
        Ok(json!({"entries": list::find(&query, &all), "saved": saved}))
    }

    fn the_app(caller: &Caller) -> Result<(), ApiError> {
        if caller.tier == Tier::App && caller.client == ClientKind::App {
            Ok(())
        } else {
            Err(ApiError::new(
                ErrorCode::Forbidden,
                "only the Notchling app may answer the vault",
            ))
        }
    }

    fn use_secrets(&self, caller: &Caller, args: &Value, live: bool) -> Result<Value, ApiError> {
        let run = vault_exec::run_of(args)?;
        let output = vault_open::Output::of(live, caller, args)?;
        let folder = vault_exec::folder_of(&run);
        let command = crate::vault_cli::shown(&run.argv);
        let mut trail = Trail::new(folder.clone(), command.clone());
        trail.live = live;
        match self.use_inner(caller, args, (&folder, &command), &mut trail) {
            Ok(pairs) => {
                if !self.note_used(&trail, SecretResult::Given, true) {
                    return Err(failed(LOG_DOWN));
                }
                self.keep_grant(trail.grant.take());
                let (env, hide) = list::environment(&pairs);
                drop(pairs);
                let switch = self.switch.clone();
                let still = move || switch.is_on() && notchling_local_api::caller_still_there();
                Ok(output.run(&run, &env, &hide, &still, &|| true, &|| None))
            }
            Err((e, result)) => {
                if !trail.names.is_empty() {
                    self.note_used(&trail, result, false);
                }
                Err(e)
            }
        }
    }

    pub fn release_inside(
        &self,
        caller: &Caller,
        names: &[String],
        (folder, command): (&str, &str),
    ) -> Result<Vec<(VaultEntry, VaultValue)>, ApiError> {
        if !self.switch.is_on() {
            return Err(self.switch.refusal());
        }
        let mut trail = Trail::new(folder.to_string(), command.to_string());
        let always = || Ok(());
        let released = self.release_picked(
            &Who::Caller(caller),
            names,
            (folder, command),
            (&mut trail, &always),
        );
        match released {
            Ok(pairs) if self.note_used(&trail, SecretResult::Given, true) => {
                self.keep_grant(trail.grant.take());
                Ok(pairs)
            }
            Ok(_) => Err(failed(LOG_DOWN)),
            Err((e, result)) => {
                if !trail.names.is_empty() {
                    self.note_used(&trail, result, false);
                }
                Err(e)
            }
        }
    }

    fn use_inner(
        &self,
        caller: &Caller,
        args: &Value,
        (folder, command): (&str, &str),
        trail: &mut Trail,
    ) -> Result<Vec<(VaultEntry, VaultValue)>, (ApiError, SecretResult)> {
        let none = |e: ApiError| (e, SecretResult::Failed);
        let bad = || ApiError::bad_request("vault.use takes {names: [name, …], argv, folder}");
        let names: Vec<String> = match args.get("names").and_then(Value::as_array) {
            Some(list) if !list.is_empty() && list.len() <= MAX_NAMES => list
                .iter()
                .map(|n| n.as_str().map(str::to_string).ok_or_else(bad))
                .collect::<Result<_, _>>()
                .map_err(none)?,
            _ => return Err(none(bad())),
        };
        let always = || Ok(());
        self.release_picked(
            &Who::Caller(caller),
            &names,
            (folder, command),
            (trail, &always),
        )
    }

    fn admin_secret(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        if caller.tier != Tier::App || caller.client != ClientKind::App {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "only the Notchling app may read the vault for a machine's admin password",
            ));
        }
        let bad = || ApiError::bad_request("vault.admin takes {name, machine}");
        let name = text(args, "name", MAX_SHORT)?.ok_or_else(bad)?;
        let machine = text(args, "machine", MAX_SHORT)?.ok_or_else(bad)?;
        let id = name.to_lowercase();
        if !self.entries()?.iter().any(|e| e.id() == id) {
            return Err(failed(format!("{name} isn't in the Vault.")));
        }
        let reason = format!("sudo on {machine}");
        let mut trail = Trail::new(String::new(), reason.clone());
        let always = || Ok(());
        let released = self.release_picked(
            &Who::Machine(&machine),
            std::slice::from_ref(&name),
            ("", &reason),
            (&mut trail, &always),
        );
        match released {
            Ok(pairs) => {
                let secret = pairs
                    .into_iter()
                    .next()
                    .map(|(_, value)| value.secret)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| failed(format!("{name} has no password saved.")));
                let result = if secret.is_ok() {
                    SecretResult::Given
                } else {
                    SecretResult::Failed
                };
                if !self.note_used(&trail, result, secret.is_ok()) {
                    return Err(failed(LOG_DOWN));
                }
                let secret = secret?;
                self.keep_grant(trail.grant.take());
                Ok(json!({"secret": secret}))
            }
            Err((e, result)) => {
                if !trail.names.is_empty() {
                    self.note_used(&trail, result, false);
                }
                Err(e)
            }
        }
    }

    fn save(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let request = match text(args, "consentId", MAX_SHORT)? {
            Some(id) => Some(id),
            None => text(args, "request", MAX_SHORT)?,
        };
        if request.is_some() {
            Self::the_app(caller)?;
        }
        let mut entry = entry_from(args.get("entry"))?;
        let value = value_from(args.get("value"))?;
        let replacing = text(args, "replacing", MAX_SHORT)?;
        if entry.ask.is_none() {
            let known = |id: &str| -> Result<bool, ApiError> {
                Ok(self.entries()?.iter().any(|e| e.id() == id))
            };
            let old = replacing.as_deref().unwrap_or(&entry.name).to_lowercase();
            if !known(&old)? {
                entry.ask = Some(true);
            }
        }
        let mut used = match (&request, self.consent.get()) {
            (Some(id), Some(consent)) => Some(self.begin_answer(consent, caller, id)?),
            _ => None,
        };
        let shown = match &used {
            Some(answering) => match self.holds(answering.form(), replacing.as_deref()) {
                Ok(shown) => Some(shown),
                Err(e) => {
                    answering.withdraw();
                    return Err(e);
                }
            },
            None => None,
        };
        if let Some(answering) = used.as_mut() {
            answering.join_twins(caller);
        }
        let renaming = used.as_ref().is_some_and(|a| a.renames(&entry));
        let taken = Cell::new(false);
        let still = |current: Option<&VaultEntry>, old: Option<&VaultEntry>| match (&used, &shown) {
            (Some(answering), Some((existing, revision))) => {
                if answering.live() && renaming && current.is_some() {
                    taken.set(true);
                    return false;
                }
                answering.live()
                    && current.is_none_or(|c| old.is_some_and(|o| o.id() == c.id()))
                    && match (existing, old) {
                        (false, None) => true,
                        (true, Some(old)) => revision.as_deref() == Some(old.revision().as_str()),
                        _ => false,
                    }
            }
            _ => true,
        };
        let ended = |outcome: Result<Value, String>| {
            if let Some(answering) = &used {
                answering.finish(outcome);
            }
        };
        let (saved, old) =
            match self
                .store
                .save_replacing(&entry, value, replacing.as_deref(), &now_iso(), &still)
            {
                Ok(done) => done,
                Err(
                    notchling_engine::vault::VaultError::Changed
                    | notchling_engine::vault::VaultError::NoSuchSecret(_),
                ) if used.is_some() => {
                    if let Some(answering) = &used {
                        if taken.get() {
                            answering.release();
                            return Err(save_request::name_taken(&entry.name));
                        }
                        answering.withdraw();
                    }
                    return Err(drifted());
                }
                Err(e) => {
                    ended(Err(e.to_string()));
                    return Err(failed(e.to_string()));
                }
            };
        let mut names = vec![saved.entry.name.as_str()];
        if let Some(old) = old.as_ref().filter(|o| o.id() != saved.entry.id()) {
            names.push(old.name.as_str());
        }
        self.publish_changed(&names, saved.value_changed);
        self.note_saved(old.as_ref(), &saved);
        let answered = used.is_some();
        let requested = used.as_ref().map(|a| a.primary().target.clone());
        ended(Ok(json!({"entry": entry_json(&saved.entry),
                        "savedName": saved.entry.name, "requestedName": requested})));
        Ok(json!({"entry": entry_json(&saved.entry), "answered": answered}))
    }

    fn holds(
        &self,
        row: &notchling_engine::consent::Consent,
        replacing: Option<&str>,
    ) -> Result<(bool, Option<String>), ApiError> {
        let Some(existing) = row.change.get("existing").and_then(Value::as_bool) else {
            return Err(drifted());
        };
        if replacing.is_some() != existing || replacing.is_some_and(|name| name != row.target) {
            return Err(drifted());
        }
        let current = self
            .store
            .entry(&row.target)
            .map_err(|e| failed(e.to_string()))?;
        let revision = row
            .change
            .get("revision")
            .and_then(Value::as_str)
            .map(str::to_string);
        match (existing, current) {
            (false, None) => Ok((existing, revision)),
            (true, Some(now)) if revision.as_deref() == Some(now.revision().as_str()) => {
                Ok((existing, revision))
            }
            _ => Err(drifted()),
        }
    }

    fn remove(&self, args: &Value) -> Result<Value, ApiError> {
        let name = text(args, "name", MAX_SHORT)?
            .ok_or_else(|| ApiError::bad_request("vault.remove takes {name}"))?;
        self.forget_admin_grants(&name);
        let removed = self
            .store
            .remove(&name)
            .map_err(|e| failed(e.to_string()))?;
        if removed {
            self.publish_changed(&[name.as_str()], true);
            self.note_entry(&name, EntryAction::Removed);
        }
        Ok(json!({"removed": removed}))
    }

    fn note_saved(&self, old: Option<&VaultEntry>, saved: &notchling_engine::vault::Saved) {
        let flag_only = old.is_some_and(|old| {
            let mut same = old.clone();
            same.ask = saved.entry.ask;
            same.updated = saved.entry.updated.clone();
            same.rev = saved.entry.rev;
            same == saved.entry && !saved.value_changed && old.asks() != saved.entry.asks()
        });
        let action = match (flag_only, saved.entry.asks()) {
            (true, true) => EntryAction::AskFirstOn,
            (true, false) => EntryAction::AskFirstOff,
            _ => EntryAction::Saved,
        };
        self.note_entry(&saved.entry.name, action);
        if let Some(old) = old.filter(|o| o.id() != saved.entry.id()) {
            self.note_entry(&old.name, EntryAction::Removed);
        }
    }

    fn publish_changed(&self, names: &[&str], value_changed: bool) {
        let mut data = Map::new();
        data.insert("names".into(), json!(names));
        data.insert("value_changed".into(), json!(value_changed));
        self.room
            .publish(topics::VAULT, topics::VAULT_CHANGED, &Value::Object(data));
    }
}

#[path = "asks.rs"]
mod asks;
#[path = "inbox.rs"]
mod inbox;
#[path = "release.rs"]
mod release;
#[cfg(all(test, unix))]
#[path = "review_tests.rs"]
mod review_tests;
#[path = "save_request.rs"]
mod save_request;
#[path = "events.rs"]
mod vault_events;
#[path = "exec.rs"]
pub mod vault_exec;
#[cfg(test)]
#[path = "exec_tests.rs"]
mod vault_exec_tests;
#[path = "open.rs"]
pub mod vault_open;
#[cfg(all(test, unix))]
#[path = "open_tests.rs"]
mod vault_open_tests;

#[cfg(test)]
#[path = "ops_admin_tests.rs"]
mod admin_tests;
#[cfg(test)]
#[path = "ops_consent_tests.rs"]
mod consent_tests;

#[cfg(test)]
#[path = "ops_events_tests.rs"]
mod events_tests;
#[cfg(test)]
#[path = "ops_form_cancel_tests.rs"]
mod form_cancel_tests;
#[cfg(test)]
#[path = "ops_naming_tests.rs"]
mod naming_tests;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "ops_pending_tests.rs"]
pub mod pending_tests;
#[cfg(test)]
#[path = "release_tests.rs"]
mod release_tests;
#[cfg(test)]
#[path = "ops_rename_tests.rs"]
mod rename_tests;
#[cfg(test)]
#[path = "ops_snapshot_tests.rs"]
mod snapshot_tests;
#[cfg(any(test, feature = "testkit"))]
#[cfg_attr(
    not(test),
    allow(dead_code, unused_imports, unused_macros, unused_variables)
)]
#[path = "ops_tests.rs"]
pub mod tests;
#[cfg(test)]
#[path = "ops_inbox_tests.rs"]
mod vault_ops_inbox_tests;
#[cfg(test)]
#[path = "ops_worker_tests.rs"]
mod worker_tests;

impl OpGroup for VaultOps {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        VaultOps::spec(self, op)
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        VaultOps::call(self, caller, op, args)
    }

    fn topics(&self) -> &[&'static str] {
        &[topics::VAULT]
    }

    fn topic_tier(&self, topic: &str) -> Option<Tier> {
        (topic == topics::VAULT).then_some(Tier::App)
    }
}
