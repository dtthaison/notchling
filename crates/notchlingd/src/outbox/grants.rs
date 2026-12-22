use super::*;
use crate::consent_say_grants::{grant_of, GrantRows};
use notchling_engine::consent::plain_message;
use notchling_events::kinds::choices::SayGrantThen;
use notchling_local_api::AgentIdentity;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

const NOT_LOGGED: &str = crate::consent_say_grants::NOT_LOGGED;

pub(crate) fn row_session(who: AgentIdentity) -> Option<String> {
    let prefix = notchling_engine::contract::Tool::parse(who.tool.name())
        .map_or("", |tool| tool.row_prefix());
    who.session.map(|session| match session.contains(':') {
        true => session,
        false => format!("{prefix}{session}"),
    })
}

impl OutboxOps {
    pub(crate) fn grant_gate_for(&self, row: &Row) -> Option<Arc<Mutex<()>>> {
        grant_of(row.options.as_ref())?;
        self.cards().ok().map(|consent| consent.grant_gate())
    }

    pub(crate) fn still_granted(&self, row: &Row) -> bool {
        grant_of(row.options.as_ref()).is_none_or(|grant| {
            self.cards()
                .is_ok_and(|consent| matches!(consent.live_grant(grant), Ok(Some(_))))
        })
    }

    pub(crate) fn hold_grant<'g>(
        &self,
        row: &Row,
        gate: Option<&'g Mutex<()>>,
    ) -> Result<Option<MutexGuard<'g, ()>>, bool> {
        let held = match gate.map(Mutex::try_lock) {
            None => None,
            Some(Ok(held)) => Some(held),
            Some(Err(TryLockError::Poisoned(held))) => Some(held.into_inner()),
            Some(Err(TryLockError::WouldBlock)) => return Err(false),
        };
        if !self.still_granted(row) {
            self.give_back(row);
            return Err(true);
        }
        Ok(held)
    }

    pub(super) fn grant_covers(&self, op: &str, row: &Row, args: &Value) -> Result<bool, ApiError> {
        let Some(grant) = grant_of(row.options.as_ref()) else {
            return Ok(true);
        };
        let holding = op == ops::OUTBOX_HOLD && args["on"] == json!(true);
        if op == ops::OUTBOX_REMOVE || holding {
            return Ok(true);
        }
        let consent = self.cards()?;
        let Some(grant) = consent.live_grant(grant)? else {
            return Ok(false);
        };
        let text = args["text"]
            .as_str()
            .filter(|_| op == ops::OUTBOX_EDIT)
            .unwrap_or(&row.text);
        if !plain_message(text) {
            return Ok(false);
        }
        let edits = op == ops::OUTBOX_EDIT && args["dryRun"] != json!(true);
        if edits && !consent.note_say_grant(SayGrantThen::Used, &grant) {
            return Err(failed(NOT_LOGGED));
        }
        Ok(true)
    }

    pub(super) fn approved_by_user(&self, row: &Row) -> Result<(), ApiError> {
        if grant_of(row.options.as_ref()).is_none() {
            return Ok(());
        }
        self.store.forget_by(&row.id).map_err(|_| save_failed())
    }
}

impl GrantRows for OutboxOps {
    fn dropped(&self, grant: &str) {
        let Ok(rows) = self.store.list(None) else {
            return;
        };
        let under = rows
            .iter()
            .filter(|row| grant_of(row.options.as_ref()) == Some(grant));
        for row in under.filter(|row| row.state != State::Sending) {
            if self.remove_row(row, None, false).is_err() {
                self.wake_session(&row.session);
            }
        }
    }

    fn moved(&self, from: &str, to: &str) {
        let _ = self.store.regrant(from, to);
    }
}
