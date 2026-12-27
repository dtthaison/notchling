use super::*;
use notchling_engine::contract::WhenSending;

const PULLED_REST_MS: i64 = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Open,
    Typed,
    TakenBack,
}

#[derive(Default)]
pub struct Untyped(HashMap<String, Phase>);

pub(crate) struct OpenSend<'a> {
    ops: &'a OutboxOps,
    id: String,
}

impl OpenSend<'_> {
    pub(crate) fn was_taken_back(self) -> bool {
        lock(&self.ops.untyped).0.remove(&self.id) == Some(Phase::TakenBack)
    }
}

impl Drop for OpenSend<'_> {
    fn drop(&mut self) {
        lock(&self.ops.untyped).0.remove(&self.id);
    }
}

impl OutboxOps {
    pub(crate) fn open_send(&self, row: &Row) -> Option<OpenSend<'_>> {
        if row.tool.when_sending() != WhenSending::UntilTyped {
            return None;
        }
        lock(&self.untyped).0.insert(row.id.clone(), Phase::Open);
        Some(OpenSend {
            ops: self,
            id: row.id.clone(),
        })
    }

    pub(crate) fn begin_typing(&self, row: &Row) -> bool {
        let shown = self.waits_for_its_session(row);
        match lock(&self.untyped).0.get_mut(&row.id) {
            Some(Phase::TakenBack) => return false,
            Some(phase) => *phase = Phase::Typed,
            None => return true,
        }
        if shown {
            self.publish_changed(row);
        }
        true
    }

    pub(crate) fn taken_back(&self, row: &Row) -> bool {
        lock(&self.untyped).0.get(&row.id) == Some(&Phase::TakenBack)
    }

    pub(super) fn waits_for_its_session(&self, row: &Row) -> bool {
        row.state == State::Sending
            && self.shown(&row.id) == Some(Why::Waking)
            && lock(&self.untyped).0.get(&row.id) == Some(&Phase::Open)
    }

    pub(super) fn pull_untyped(&self, id: &str, from: Option<&str>) -> Result<bool, ApiError> {
        let mut untyped = lock(&self.untyped);
        let Some(phase) = untyped.0.get_mut(id).filter(|p| **p == Phase::Open) else {
            return Ok(false);
        };
        let row = self.store.get(id).map_err(|_| save_failed())?;
        let Some(row) = row.filter(|row| row.state == State::Sending) else {
            return Ok(false);
        };
        if from.is_some_and(|from| from != row.text) {
            return Err(failed(CHANGED));
        }
        let now = self.now();
        let tries = row.tries.saturating_sub(1);
        let back = self.store.untake(id, row.clear_box, tries, now);
        if back.map_err(|_| save_failed())? != Change::Done {
            return Ok(false);
        }
        *phase = Phase::TakenBack;
        let _ = self.store.hold(id, Some(now + PULLED_REST_MS), now);
        Ok(true)
    }

    pub(super) fn change_untyped(
        &self,
        id: &str,
        whose: &Whose,
        from: Option<&str>,
        change: impl Fn() -> Result<Change, String>,
    ) -> Result<Change, ApiError> {
        match self.change(id, whose, &change)? {
            Change::Busy if self.pull_untyped(id, from)? => self.change(id, whose, &change),
            done => Ok(done),
        }
    }
}
