use crate::consent_ops::{failed, forbidden, ConsentOps};
use notchling_engine::consent::{say_window, SayGrant};
use notchling_events::field_ref::Ref;
use notchling_events::kinds::agents::AgentSayGrant;
use notchling_events::kinds::choices::{AgentTool, SayGrantThen};
use notchling_events::spec::Outcome;
use notchling_events::Event;
use notchling_local_api::ApiError;
use serde_json::Value;

const NO_GRANT: &str =
    "Only a message from a verified session can be allowed for a while. Allow it once.";

impl ConsentOps {
    pub(crate) fn grant_asked(
        &self,
        id: &str,
        allow: bool,
        window: Option<&Value>,
    ) -> Result<Option<SayGrant>, ApiError> {
        let window = match window {
            None | Some(Value::Null) => return Ok(None),
            Some(word) => word
                .as_str()
                .and_then(say_window)
                .ok_or_else(|| ApiError::bad_request("for is 8h or 7d."))?,
        };
        if !allow {
            return Err(ApiError::bad_request("for goes with a yes only."));
        }
        let row = self.store.get(id).map_err(failed)?;
        let now = self.now();
        row.and_then(|row| SayGrant::from_card(&row, window, now))
            .map(Some)
            .ok_or_else(|| forbidden(NO_GRANT, "no_grant"))
    }

    pub(crate) fn make_say_grant(&self, grant: SayGrant) -> Result<(), ApiError> {
        let replaced = self.store.add_say_grant(&grant).map_err(failed)?;
        for old in &replaced {
            self.note_say_grant(SayGrantThen::Ended, old);
        }
        self.note_say_grant(SayGrantThen::Made, &grant);
        Ok(())
    }

    pub(crate) fn say_grants(&self) -> Result<Vec<SayGrant>, ApiError> {
        self.expire_say_grants();
        self.store.say_grants(self.now()).map_err(failed)
    }

    pub(crate) fn end_say_grant(&self, grant: &SayGrant) -> Result<bool, ApiError> {
        let ended = self
            .store
            .end_say_grant(&grant.id, self.now())
            .map_err(failed)?;
        if ended {
            self.note_say_grant(SayGrantThen::Ended, grant);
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
        for grant in self.store.expire_say_grants(self.now()).unwrap_or_default() {
            self.note_say_grant(SayGrantThen::Expired, &grant);
        }
    }

    pub(crate) fn note_say_grant(&self, then: SayGrantThen, grant: &SayGrant) {
        let Some(events) = self.events.as_ref() else {
            return;
        };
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
        ));
    }
}
