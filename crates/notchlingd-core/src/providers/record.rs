use crate::account_ids::AccountIds;
use crate::acting_ops::Room;
use notchling_engine::providers::{AccountError, AccountProvider, SwitchWhy};
use notchling_events::field::Percent;
use notchling_events::kinds::accounts::{AccountCause, AccountLogin, AccountSwitched, LoginAction};
use notchling_events::kinds::choices::{DoneOrFailed, Provider};
use notchling_events::spec::Outcome;
use notchling_events::{Account, Emit, Event, Ref};
use notchling_local_api::topics;
use serde_json::json;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, PartialEq, Eq)]
pub struct Unread;

pub trait LastSwitched: Send + Sync {
    fn last(&self, provider: Provider) -> Result<Option<String>, Unread>;
}

#[derive(Default)]
struct Seen {
    seeded: bool,
    id: Option<String>,
    moving: usize,
}

pub struct Recorder {
    events: Arc<dyn Emit>,
    history: Arc<dyn LastSwitched>,
    ids: AccountIds,
    room: Arc<dyn Room>,
    seen: Mutex<HashMap<&'static str, Seen>>,
}

pub struct Moving<'a> {
    recorder: &'a Recorder,
    provider: &'a dyn AccountProvider,
    why: SwitchWhy,
    to: Option<String>,
}

impl Moving<'_> {
    pub fn ended(mut self, why: SwitchWhy) {
        self.why = why;
    }

    pub fn switched(mut self, why: SwitchWhy, to: &str) {
        self.why = why;
        self.to = Some(to.to_owned());
    }
}

impl Drop for Moving<'_> {
    fn drop(&mut self) {
        let Some(tool) = self.provider.logged_as() else {
            return;
        };
        let mut seen = self.recorder.lock();
        let entry = seen.entry(tool.name()).or_default();
        entry.moving = entry.moving.saturating_sub(1);
        let to = self.to.take();
        if to.is_none() && entry.moving > 0 {
            return;
        }
        self.recorder
            .note(entry, tool, self.provider, to, &self.why);
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

impl Recorder {
    pub fn for_daemon(
        data_dir: &Path,
        events: Arc<dyn Emit>,
        history: Arc<dyn LastSwitched>,
        room: Arc<dyn Room>,
    ) -> Arc<Recorder> {
        let ids = AccountIds::in_dir(&data_dir.join("daemon"));
        Arc::new(Recorder::new(events, history, ids, room))
    }

    pub fn new(
        events: Arc<dyn Emit>,
        history: Arc<dyn LastSwitched>,
        ids: AccountIds,
        room: Arc<dyn Room>,
    ) -> Recorder {
        Recorder {
            events,
            history,
            ids,
            room,
            seen: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<&'static str, Seen>> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn opaque(&self, provider: &dyn AccountProvider, raw: &str) -> Option<String> {
        self.ids.id(provider.id().as_str(), raw)
    }

    fn note(
        &self,
        entry: &mut Seen,
        tool: Provider,
        provider: &dyn AccountProvider,
        to: Option<String>,
        why: &SwitchWhy,
    ) {
        let switched = to.is_some();
        let Some(active) = to
            .or_else(|| provider.state().active_id)
            .and_then(|raw| self.opaque(provider, &raw))
        else {
            return;
        };
        if !entry.seeded {
            match self.history.last(tool) {
                Ok(last) => entry.id = last,
                Err(Unread) if !switched => return,
                Err(Unread) => {}
            }
            entry.seeded = true;
        }
        if entry.id.as_deref() == Some(active.as_str()) {
            return;
        }
        let first_sight = entry.id.is_none() && why.cause == AccountCause::Other;
        let from = entry.id.replace(active.clone());
        if first_sight {
            return;
        }
        self.events.push(Event::new(
            &AccountSwitched {
                provider: tool,
                from: from.as_deref().map(Ref::<Account>::new),
                to: Ref::<Account>::new(&active),
                cause: why.cause,
                window: why.window,
                used_pct: why
                    .used_pct
                    .map(|p| Percent::new(p.max(0.0).round() as u64)),
                result: DoneOrFailed::Done,
            },
            Outcome::Ok,
            now_ms(),
        ));
    }

    pub fn noticed(&self, provider: &dyn AccountProvider) {
        let Some(tool) = provider.logged_as() else {
            return;
        };
        let mut seen = self.lock();
        let entry = seen.entry(tool.name()).or_default();
        if entry.moving == 0 {
            self.note(entry, tool, provider, None, &SwitchWhy::OTHER);
        }
    }

    pub fn moving<'a>(&'a self, provider: &'a dyn AccountProvider) -> Moving<'a> {
        if let Some(tool) = provider.logged_as() {
            let mut seen = self.lock();
            let entry = seen.entry(tool.name()).or_default();
            if entry.moving == 0 {
                self.note(entry, tool, provider, None, &SwitchWhy::OTHER);
            }
            entry.moving += 1;
        }
        Moving {
            recorder: self,
            provider,
            why: SwitchWhy::OTHER,
            to: None,
        }
    }

    pub fn switch(
        &self,
        provider: &dyn AccountProvider,
        id: &str,
        why: SwitchWhy,
        work: impl FnOnce() -> Result<(), AccountError>,
    ) -> Result<(), AccountError> {
        let moving = self.moving(provider);
        let done = work();
        if done.is_ok() {
            moving.switched(why, id);
            if why.cause == AccountCause::LimitAuto {
                self.room.publish(
                    topics::PROVIDERS,
                    topics::PROVIDERS_CHANGED,
                    &json!({
                        "provider": provider.id().as_str(), "reason": "switch", "id": id,
                        "state": "done", "cause": why.cause.name(),
                    }),
                );
            }
        }
        done
    }

    fn login(
        &self,
        provider: &dyn AccountProvider,
        raw: &str,
        action: LoginAction,
        result: DoneOrFailed,
    ) {
        let Some(tool) = provider.logged_as() else {
            return;
        };
        let Some(account) = self.opaque(provider, raw) else {
            return;
        };
        self.events.push(Event::new(
            &AccountLogin {
                provider: tool,
                account: Ref::<Account>::new(&account),
                action,
                result,
            },
            match result {
                DoneOrFailed::Done => Outcome::Ok,
                _ => Outcome::Failed,
            },
            now_ms(),
        ));
    }

    pub fn added(&self, provider: &dyn AccountProvider, raw: &str) {
        self.login(provider, raw, LoginAction::Added, DoneOrFailed::Done);
    }

    pub fn removed(&self, provider: &dyn AccountProvider, raw: &str, result: DoneOrFailed) {
        self.login(provider, raw, LoginAction::Removed, result);
    }
}
