use super::{bad, dry_run, forbidden, text_of, Action, SessionAsks, Target};
use crate::consent_ops::lock;
use crate::consent_say_grants::{sending_under, NOT_LOGGED};
use notchling_engine::consent::{plain_message, SayGrant};
use notchling_events::kinds::choices::SayGrantThen;
use notchling_local_api::{AgentIdentity, ApiError, Caller, ClientKind, ErrorCode, Tier};
use serde_json::{json, Value};

const END_USAGE: &str = "session.grants.end takes {\"id\": text}";
const NO_GRANT: &str = "No such grant.";
const OVER: &str = "That is 30 messages this hour to other sessions. Try again later.";

fn from_app(caller: &Caller) -> bool {
    caller.tier == Tier::App && caller.client == ClientKind::App
}

fn shown(grant: &SayGrant) -> Value {
    json!({
        "id": grant.id, "tool": grant.tool, "from": grant.sender, "to": grant.receiver,
        "toName": grant.receiver_name, "organization": grant.organization,
        "madeMs": grant.made_ms, "untilMs": grant.expires_ms,
    })
}

impl SessionAsks {
    pub(super) fn say_other(
        &self,
        caller: &Caller,
        args: &Value,
        target: &Target,
        text: Option<&str>,
        who: &AgentIdentity,
        organization: String,
    ) -> Result<Value, ApiError> {
        let plain = text.is_some_and(plain_message)
            && args["delivery"].as_str().unwrap_or("queue") == "queue";
        let found = match plain {
            true => self.grant_for(who, target, &organization)?,
            false => None,
        };
        if let Some(grant) = found {
            let gate = self.consent.grant_gate();
            let _held = lock(&gate);
            if let Some(grant) = self.consent.live_grant(&grant.id)? {
                return self.under_grant(args, target, text, organization, &grant);
            }
        }
        self.card(caller, args, target, Action::Say, text, organization)
    }

    fn mine(&self, grant: &SayGrant, who: &AgentIdentity) -> bool {
        let Some(session) = who.session.as_deref().filter(|_| who.verified) else {
            return false;
        };
        let tool = who.tool.name();
        grant.is_sender(tool, session)
            || grant.is_receiver(tool, session)
            || self.dir.find(&grant.receiver).is_some_and(|row| {
                row.tool == tool && row.also.iter().any(|other| other == session)
            })
    }

    fn grant_for(
        &self,
        who: &AgentIdentity,
        target: &Target,
        organization: &str,
    ) -> Result<Option<SayGrant>, ApiError> {
        if who.organization.as_deref() != Some(organization) {
            return Ok(None);
        }
        let Some(session) = who.session.as_deref().filter(|_| who.verified) else {
            return Ok(None);
        };
        Ok(self.consent.say_grants()?.into_iter().find(|g| {
            g.is_sender(who.tool.name(), session)
                && g.receiver == target.id
                && g.organization == organization
                && g.holds(self.consent.now())
        }))
    }

    fn under_grant(
        &self,
        args: &Value,
        target: &Target,
        text: Option<&str>,
        organization: String,
        grant: &SayGrant,
    ) -> Result<Value, ApiError> {
        let now = (self.clock)();
        let room = if dry_run(args) {
            self.children.has_free(&grant.sender, now)
        } else {
            self.children.take_free(&grant.sender, now)
        };
        if !room {
            let wait = self.children.retry_after_ms(&grant.sender, now);
            return Err(ApiError::new(ErrorCode::Failed, OVER)
                .with_reason("busy")
                .with_field("retryAfterMs", json!(wait)));
        }
        if !dry_run(args) && !self.consent.note_say_grant(SayGrantThen::Used, grant) {
            return Err(ApiError::new(ErrorCode::Failed, NOT_LOGGED).with_reason("not_logged"));
        }
        let _tag = sending_under(&grant.id);
        let mut out = self.free(args, target, Action::Say, text, organization)?;
        out["grant"] = json!({"id": grant.id, "untilMs": grant.expires_ms});
        Ok(out)
    }

    pub(super) fn grants(&self, caller: &Caller) -> Result<Value, ApiError> {
        let who = self.consent.who(caller);
        let all = from_app(caller);
        let rows: Vec<Value> = self
            .consent
            .say_grants()?
            .iter()
            .filter(|g| all || self.mine(g, &who))
            .map(shown)
            .collect();
        let verified = who.verified && who.session.is_some();
        Ok(json!({"grants": rows, "verified": all || verified}))
    }

    pub(super) fn end_grant(&self, caller: &Caller, args: &Value) -> Result<Value, ApiError> {
        let id = text_of(args, "id", END_USAGE)?;
        let who = self.consent.who(caller);
        let all = from_app(caller);
        let grant = self
            .consent
            .say_grants()?
            .into_iter()
            .find(|g| g.id == id)
            .ok_or_else(|| bad(NO_GRANT).with_reason("no_grant"))?;
        if !all && !self.mine(&grant, &who) {
            return Err(forbidden(NO_GRANT, "no_grant"));
        }
        if dry_run(args) {
            return Ok(json!({"dryRun": true, "would": "apply", "grant": shown(&grant)}));
        }
        let ended = self.consent.end_say_grant(&grant)?;
        Ok(json!({"ended": ended, "id": grant.id}))
    }
}
