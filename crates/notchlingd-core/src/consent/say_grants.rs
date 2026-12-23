use crate::consent_ops::{failed, forbidden, lock, ConsentOps};
use notchling_engine::consent::{
    offers_windows, say_window, Consent, SayGrant, SayPass, SAY_WINDOWS,
};
use notchling_events::field_ref::Ref;
use notchling_events::kinds::agents::AgentSayGrant;
use notchling_events::kinds::choices::{AgentTool, SayGrantThen};
use notchling_events::spec::Outcome;
use notchling_events::Event;
use notchling_local_api::{AgentIdentity, ApiError, Caller};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock, Weak};

const NO_GRANT: &str =
    "Only a plain message from a verified session can be allowed for a while. Allow it once.";
pub(crate) const NOT_LOGGED: &str = "The Audit can't be written, so nothing was sent or allowed.";
const NOT_MADE: &str =
    "The message was sent, but allowing more for a while failed. The next one asks again.";
const TAG: &str = "grant";
const ALLOW_FOR: &str = "allowFor";
const ANSWER_USAGE: &str =
    "consent.answer takes {consentId, decision: \"allow\" | \"deny\", for?: \"8h\" | \"7d\", parts?, note?}";

pub(crate) trait GrantRows: Send + Sync {
    fn drop_ended(&self);
}

pub(crate) struct Say<'a> {
    pub who: &'a AgentIdentity,
    pub session: &'a str,
    pub text: &'a str,
    pub steer: bool,
    pub dry: bool,
}

pub(crate) enum May {
    Ask,
    Free,
    Under(SayGrant),
}

pub(crate) trait Says: Send + Sync {
    fn may_say(&self, say: &Say<'_>) -> Result<May, ApiError>;
}

#[derive(Default)]
pub(crate) struct Grants {
    gate: Arc<Mutex<()>>,
    rows: OnceLock<Weak<dyn GrantRows>>,
    says: OnceLock<Weak<dyn Says>>,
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

    fn grant_applied(&self, row: &Consent) -> Result<(), ApiError> {
        let Some(window) = row.change[ALLOW_FOR].as_str().and_then(say_window) else {
            return Ok(());
        };
        if self.say_pass(&row.id)? == SayPass::Live {
            return Ok(());
        }
        let grant = SayGrant::from_card(row, window, self.now())
            .ok_or_else(|| forbidden(NO_GRANT, "no_grant"))?;
        self.make_say_grant(&grant)
    }

    pub(crate) fn applied_result(&self, row: &Consent, result: Option<&Value>) -> Option<Value> {
        if self.grant_applied(row).is_ok() {
            return result.cloned();
        }
        let kept = result.filter(|result| result.is_object()).cloned();
        let mut out = kept.unwrap_or_else(|| json!({}));
        out[TAG] = json!({"made": false, "message": NOT_MADE});
        Some(out)
    }

    pub(crate) fn watch_grant_rows(&self, rows: Weak<dyn GrantRows>) {
        let _ = self.grants.rows.set(rows);
    }

    pub(crate) fn watch_says(&self, says: Weak<dyn Says>) {
        let _ = self.grants.says.set(says);
    }

    pub(crate) fn may_say(&self, say: &Say<'_>) -> Result<May, ApiError> {
        match self.grants.says.get().and_then(Weak::upgrade) {
            Some(says) => says.may_say(say),
            None => Ok(May::Ask),
        }
    }

    fn grant_rows(&self) -> Option<Arc<dyn GrantRows>> {
        self.grants.rows.get().and_then(Weak::upgrade)
    }

    pub(crate) fn grant_gate(&self) -> Arc<Mutex<()>> {
        self.grants.gate.clone()
    }

    pub(crate) fn say_pass(&self, id: &str) -> Result<SayPass, ApiError> {
        self.store.say_pass(id, self.now()).map_err(failed)
    }

    fn make_say_grant(&self, grant: &SayGrant) -> Result<(), ApiError> {
        if !self.note_say_grant(SayGrantThen::Made, grant) {
            return Err(failed(NOT_LOGGED));
        }
        for old in &self.store.add_say_grant(grant).map_err(failed)? {
            self.note_say_grant(SayGrantThen::Ended, old);
        }
        Ok(())
    }

    pub(crate) fn say_grants(&self) -> Result<Vec<SayGrant>, ApiError> {
        self.expire_say_grants();
        self.store.say_grants(self.now()).map_err(failed)
    }

    fn closed_grants(&self, then: SayGrantThen, grants: &[SayGrant]) {
        if grants.is_empty() {
            return;
        }
        if let Some(rows) = self.grant_rows() {
            let _ = std::thread::Builder::new()
                .name("notchling-grant-rows".into())
                .spawn(move || rows.drop_ended());
        }
        for grant in grants {
            self.note_say_grant(then, grant);
        }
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
            self.closed_grants(SayGrantThen::Ended, std::slice::from_ref(grant));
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
        let expired = self.store.expire_say_grants(self.now());
        self.closed_grants(SayGrantThen::Expired, &expired.unwrap_or_default());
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
