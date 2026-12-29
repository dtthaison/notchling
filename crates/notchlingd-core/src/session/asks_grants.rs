use super::{
    bad, dry_run, forbidden, message_fits, text_of, Action, Relation, SessionAsks, Target,
};
use crate::consent_say_grants::{sending_under, May, Say, Says, NOT_LOGGED};
use notchling_engine::consent::{plain_message, SayGrant};
use notchling_events::kinds::choices::SayGrantThen;
use notchling_local_api::{AgentIdentity, ApiError, Caller, ClientKind, ErrorCode, Tier};
use serde_json::{json, Value};

const END_USAGE: &str = "session.grants.end takes {\"id\": text}";
const NO_GRANT: &str = "No such grant.";
const OVER: &str = "That is 30 messages this hour to other sessions. Try again later.";
const OVER_CHILDREN: &str = "That is 30 messages this hour to your sessions. Try again later.";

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
    pub(super) fn say_to(
        &self,
        caller: &Caller,
        args: &Value,
        target: &Target,
        text: Option<&str>,
        who: &AgentIdentity,
        organization: String,
    ) -> Result<Value, ApiError> {
        let say = Say {
            who,
            session: &target.id,
            text: text.unwrap_or_default(),
            steer: args["delivery"] == json!("steer"),
            dry: dry_run(args),
        };
        match self.allowed(&say, target, &organization)? {
            May::Ask => self.card(caller, args, target, Action::Say, text, organization),
            May::Free => {
                let by = crate::control_stops::StopBy::Agent {
                    session: who.session.clone().filter(|_| who.verified),
                };
                crate::control_stops::with_stopper(by, || {
                    self.free(args, target, Action::Say, text, organization)
                })
            }
            May::Under(grant) => {
                let _tag = sending_under(&grant.id);
                let by = crate::control_stops::StopBy::Agent {
                    session: who.session.clone().filter(|_| who.verified),
                };
                let mut out = crate::control_stops::with_stopper(by, || {
                    self.free(args, target, Action::Say, text, organization)
                })?;
                out["grant"] = json!({"id": grant.id, "untilMs": grant.expires_ms});
                Ok(out)
            }
        }
    }

    fn allowed(&self, say: &Say<'_>, target: &Target, organization: &str) -> Result<May, ApiError> {
        let Some(session) = say.who.session.as_deref().filter(|_| say.who.verified) else {
            return Ok(May::Ask);
        };
        let (grant, over) = match self.relation(say.who, target) {
            Relation::Own => return Ok(May::Free),
            Relation::Child => (None, OVER_CHILDREN),
            Relation::Other if say.steer || !plain_message(say.text) => return Ok(May::Ask),
            Relation::Other => match self.grant_for(say.who, target, organization)? {
                Some(grant) => (Some(grant), OVER),
                None => return Ok(May::Ask),
            },
        };
        let now = (self.clock)();
        let room = match say.dry {
            true => self.children.has_free(session, now),
            false => self.children.take_free(session, now),
        };
        if !room {
            let wait = self.children.retry_after_ms(session, now);
            return Err(ApiError::new(ErrorCode::Failed, over)
                .with_reason("busy")
                .with_field("retryAfterMs", json!(wait)));
        }
        let Some(grant) = grant else {
            return Ok(May::Free);
        };
        if !say.dry && !self.consent.note_say_grant(SayGrantThen::Used, &grant) {
            return Err(ApiError::new(ErrorCode::Failed, NOT_LOGGED).with_reason("not_logged"));
        }
        Ok(May::Under(grant))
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

impl Says for SessionAsks {
    fn may_say(&self, say: &Say<'_>) -> Result<May, ApiError> {
        message_fits(say.text)?;
        let Some(target) = self.dir.find(say.session).filter(|target| !target.remote) else {
            return Ok(May::Ask);
        };
        let organization = self.check_org(say.who, &target.folder)?;
        self.allowed(say, &target, &organization)
    }
}
