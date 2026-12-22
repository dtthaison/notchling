use crate::consent_ops::{failed, forbidden, lock, ConsentOps};
use notchling_engine::consent::{offers_windows, say_window, Consent, SayGrant, SAY_WINDOWS};
use notchling_events::field_ref::Ref;
use notchling_events::kinds::agents::AgentSayGrant;
use notchling_events::kinds::choices::{AgentTool, SayGrantThen};
use notchling_events::spec::Outcome;
use notchling_events::Event;
use notchling_local_api::{ApiError, Caller};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock, Weak};

const NO_GRANT: &str =
    "Only a plain message from a verified session can be allowed for a while. Allow it once.";
pub(crate) const NOT_LOGGED: &str = "The Audit can't be written, so nothing was sent or allowed.";
const TAG: &str = "grant";
const ALLOW_FOR: &str = "allowFor";
const ANSWER_USAGE: &str =
    "consent.answer takes {consentId, decision: \"allow\" | \"deny\", for?: \"8h\" | \"7d\", parts?, note?}";

pub(crate) trait GrantRows: Send + Sync {
    fn dropped(&self, grant: &str);
    fn moved(&self, from: &str, to: &str);
}

#[derive(Default)]
pub(crate) struct Grants {
    gate: Arc<Mutex<()>>,
    rows: OnceLock<Weak<dyn GrantRows>>,
}

thread_local! {
    static UNDER: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub(crate) struct Sending;

impl Drop for Sending {
    fn drop(&mut self) {
        UNDER.with(|under| under.borrow_mut().take());
    }
}

pub(crate) fn sending_under(grant: &str) -> Sending {
    UNDER.with(|under| *under.borrow_mut() = Some(grant.to_string()));
    Sending
}

pub(crate) fn tagged(options: Option<Value>) -> Option<Value> {
    let Some(grant) = UNDER.with(|under| under.borrow().clone()) else {
        return options;
    };
    let mut options = options.unwrap_or_else(|| json!({}));
    options[TAG] = json!(grant);
    Some(options)
}

pub(crate) fn grant_of(options: Option<&Value>) -> Option<&str> {
    options?.get(TAG)?.as_str()
}

impl ConsentOps {
    pub(crate) fn answer(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        Self::app_only(caller)?;
        let id = args
            .get("consentId")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::bad_request(ANSWER_USAGE))?;
        let allow = match args.get("decision").and_then(Value::as_str) {
            Some("allow") => true,
            Some("deny") => false,
            _ => return Err(ApiError::bad_request(ANSWER_USAGE)),
        };
        let note = match args.get("note") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) => Some(
                notchling_engine::consent::clean_note(text)
                    .ok_or_else(|| ApiError::bad_request("The note is empty."))?,
            ),
            Some(_) => return Err(ApiError::bad_request(ANSWER_USAGE)),
        };
        let window = self.window_asked(id, allow, args.get("for"))?;
        let said = (args.get("parts"), note.as_deref());
        self.decide_for(id, allow, said, ("mac", window), None)
    }

    fn window_asked(
        &self,
        id: &str,
        allow: bool,
        window: Option<&Value>,
    ) -> Result<Option<&'static str>, ApiError> {
        let window = match window {
            None | Some(Value::Null) => return Ok(None),
            Some(asked) => SAY_WINDOWS
                .iter()
                .map(|(word, _)| *word)
                .find(|word| asked.as_str() == Some(word))
                .ok_or_else(|| ApiError::bad_request("for is 8h or 7d."))?,
        };
        if !allow {
            return Err(ApiError::bad_request("for goes with a yes only."));
        }
        let row = self.store.get(id).map_err(failed)?;
        row.filter(offers_windows)
            .map(|_| Some(window))
            .ok_or_else(|| forbidden(NO_GRANT, "no_grant"))
    }

    pub(crate) fn grant_applied(&self, row: &Consent) {
        let Some(window) = row.change[ALLOW_FOR].as_str().and_then(say_window) else {
            return;
        };
        if matches!(self.live_grant(&row.id), Ok(Some(_))) {
            return;
        }
        if let Some(grant) = SayGrant::from_card(row, window, self.now()) {
            let _ = self.make_say_grant(grant);
        }
    }

    pub(crate) fn watch_grant_rows(&self, rows: Weak<dyn GrantRows>) {
        let _ = self.grants.rows.set(rows);
    }

    fn grant_rows(&self) -> Option<Arc<dyn GrantRows>> {
        self.grants.rows.get().and_then(Weak::upgrade)
    }

    pub(crate) fn grant_gate(&self) -> Arc<Mutex<()>> {
        self.grants.gate.clone()
    }

    pub(crate) fn live_grant(&self, id: &str) -> Result<Option<SayGrant>, ApiError> {
        let now = self.now();
        let open = self.store.say_grants(now).map_err(failed)?;
        Ok(open.into_iter().find(|g| g.id == id && g.holds(now)))
    }

    fn make_say_grant(&self, grant: SayGrant) -> Result<(), ApiError> {
        let gate = self.grant_gate();
        let _held = lock(&gate);
        if !self.note_say_grant(SayGrantThen::Made, &grant) {
            return Err(failed(NOT_LOGGED));
        }
        let replaced = self.store.add_say_grant(&grant).map_err(failed)?;
        for old in &replaced {
            if let Some(rows) = self.grant_rows() {
                rows.moved(&old.id, &grant.id);
            }
            self.note_say_grant(SayGrantThen::Ended, old);
        }
        Ok(())
    }

    pub(crate) fn say_grants(&self) -> Result<Vec<SayGrant>, ApiError> {
        self.expire_say_grants();
        self.store.say_grants(self.now()).map_err(failed)
    }

    fn closed_grant(&self, then: SayGrantThen, grant: &SayGrant) {
        if let Some(rows) = self.grant_rows() {
            rows.dropped(&grant.id);
        }
        self.note_say_grant(then, grant);
    }

    pub(crate) fn end_say_grant(&self, grant: &SayGrant) -> Result<bool, ApiError> {
        let gate = self.grant_gate();
        let held = lock(&gate);
        let ended = self
            .store
            .end_say_grant(&grant.id, self.now())
            .map_err(failed)?;
        drop(held);
        if ended {
            self.closed_grant(SayGrantThen::Ended, grant);
        }
        Ok(ended)
    }

    pub(crate) fn end_say_grants_of(&self, row: &str) {
        for grant in self.say_grants().unwrap_or_default() {
            if grant.touches(row) {
                let _ = self.end_say_grant(&grant);
            }
        }
    }

    pub(crate) fn expire_say_grants(&self) {
        let gate = self.grant_gate();
        let held = lock(&gate);
        let expired = self.store.expire_say_grants(self.now());
        drop(held);
        for grant in expired.unwrap_or_default() {
            self.closed_grant(SayGrantThen::Expired, &grant);
        }
    }

    pub(crate) fn note_say_grant(&self, then: SayGrantThen, grant: &SayGrant) -> bool {
        self.events.as_ref().is_some_and(|events| {
            events.commit(Event::new(
                &AgentSayGrant {
                    grant: Ref::new(&grant.id),
                    then,
                    session: Some(Ref::new(&grant.sender)),
                    target: Some(Ref::new(&grant.receiver)),
                    tool: AgentTool::from_name(&grant.tool).unwrap_or(AgentTool::Unknown),
                    organization: Some(Ref::new(&grant.organization)),
                },
                Outcome::Ok,
                self.now(),
            ))
        })
    }
}
