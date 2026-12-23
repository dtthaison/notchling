use super::*;
use crate::consent_ops::lock as hold_gate;
use crate::consent_say_grants::{grant_of, GrantRows, May, Say};
use notchling_engine::consent::SayPass;
use notchling_local_api::AgentIdentity;
use std::sync::{Arc, Mutex};

const NO_LONGER: &str = "That session can't be messaged without asking any more. Ask again.";
const NOT_YET: &str = "The clock is behind the time this was allowed.";

fn held_back(row: &Row) -> bool {
    matches!(row.state, State::Box | State::Stopped)
}

pub(crate) enum Whose {
    Same,
    User,
    Grant(String),
}

pub(crate) fn row_session(who: AgentIdentity) -> Option<String> {
    let prefix = notchling_engine::contract::Tool::parse(who.tool.name())
        .map_or("", |tool| tool.row_prefix());
    who.session.map(|session| match session.contains(':') {
        true => session,
        false => format!("{prefix}{session}"),
    })
}

impl OutboxOps {
    fn grant_gate(&self) -> Option<Arc<Mutex<()>>> {
        self.cards().ok().map(|consent| consent.grant_gate())
    }

    pub(crate) fn pass(&self, row: &Row) -> Result<SayPass, ApiError> {
        match grant_of(row.options.as_ref()) {
            None => Ok(SayPass::Live),
            Some(grant) => self.cards()?.say_pass(grant),
        }
    }

    pub(crate) fn take(&self, row: &Row, now: i64) -> Result<Option<(Row, Vec<Row>)>, ApiError> {
        let gate = self.grant_gate();
        let held = gate.as_deref().map(hold_gate);
        match self.pass(row)? {
            SayPass::Live => {}
            SayPass::Paused => return Err(failed(NOT_YET)),
            SayPass::Over => {
                drop(held);
                self.drop_claimed(row)?;
                return Ok(None);
            }
        }
        let taken = self.store.take_unmoved(row, now);
        let Some(taken) = taken.map_err(|_| save_failed())? else {
            return Ok(None);
        };
        let joined = self.store.join_behind(&taken.id, now).unwrap_or_default();
        let carrier = match joined.is_empty() {
            true => None,
            false => self.store.get(&taken.id).ok().flatten(),
        };
        Ok(Some((carrier.unwrap_or(taken), joined)))
    }

    pub(crate) fn change(
        &self,
        id: &str,
        whose: &Whose,
        change: impl FnOnce() -> Result<Change, String>,
    ) -> Result<Change, ApiError> {
        let gate = self.grant_gate();
        let _held = gate.as_deref().map(hold_gate);
        if let Whose::Grant(grant) = whose {
            if self.cards()?.say_pass(grant)? != SayPass::Live {
                return Err(failed(NO_LONGER).with_reason("no_grant"));
            }
        }
        let done = change().map_err(|_| save_failed())?;
        if done == Change::Done {
            match whose {
                Whose::Same => Ok(()),
                Whose::User => self.store.forget_by(id),
                Whose::Grant(grant) => self.store.set_grant(id, grant),
            }
            .map_err(|_| save_failed())?;
        }
        Ok(done)
    }

    pub(super) fn own_change(
        &self,
        op: &str,
        row: &Row,
        who: &AgentIdentity,
        inner: &Value,
        dry: bool,
    ) -> Result<Option<Whose>, ApiError> {
        let text = match op {
            ops::OUTBOX_EDIT => text_arg(inner, "text")?,
            ops::OUTBOX_RESEND if resendable(row) => &row.text,
            ops::OUTBOX_RESEND if !held_back(row) => return Err(bad(NOTHING_TO_RESEND)),
            ops::OUTBOX_HOLD if !flag(inner, "on") => {
                let over = self.pass(row)? == SayPass::Over;
                return Ok((!over).then_some(Whose::Same));
            }
            _ => return Ok(Some(Whose::Same)),
        };
        let mine = row_session(who.clone()).is_some_and(|me| self.key_of(&me) == row.session);
        if mine {
            return Ok(Some(Whose::Same));
        }
        let options = row.options.as_ref();
        let say = Say {
            who,
            session: &row.session,
            text,
            steer: options.is_some_and(|o| o["delivery"] == json!("steer")),
            dry,
        };
        let consent = self.cards().map_err(|_| not_yours())?;
        Ok(match consent.may_say(&say)? {
            May::Ask => None,
            May::Free => Some(Whose::Same),
            May::Under(grant) => Some(Whose::Grant(grant.id)),
        })
    }
}

impl GrantRows for OutboxOps {
    fn drop_ended(&self) {
        for row in self.store.list(None).unwrap_or_default() {
            let over = matches!(self.pass(&row), Ok(SayPass::Over));
            if over && row.state != State::Sending && self.drop_granted(&row).is_err() {
                self.wake_session(&row.session);
            }
        }
    }
}
