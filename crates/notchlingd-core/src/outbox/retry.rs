use super::{baseline, Again, Owed, Postman, TICK_MS};
use notchling_engine::outbox::{
    backoff_ms, typed_command, Gate, Job, Row, State, Tried, TryEnd, Verdict, Why,
    NOT_SENT_RETRIES, UNREADABLE_AFTER_MS,
};
use notchling_engine::reply::exec::Failure;
use notchling_events::kinds::agents::OutboxThen;

pub(super) fn ignored_command(taken: &Row, end: &TryEnd, note: &Option<String>) -> bool {
    *end == TryEnd::Failed(Failure::NotSent)
        && typed_command(taken.tool, &taken.text)
        && note.is_some()
}

impl Postman {
    pub(super) fn shown_with(&self, row: &Row, verdict: &Gate, job: &Job) -> Option<Why> {
        match verdict {
            Gate::Wait { why, .. } => match why {
                Why::Checking | Why::Unreadable | Why::LoginNeeded => Some(*why),
                Why::Untrusted | Why::Waking => Some(*why),
                Why::Retry => {
                    let shown = self.inner.ops.shown(&row.id);
                    shown.filter(|shown| *shown == Why::Wake)
                }
                _ => None,
            },
            Gate::Go { .. } => (*job == Job::Done).then_some(Why::Waking),
            _ => None,
        }
    }

    pub(super) fn landed_while_waiting(&mut self, row: &Row, now: i64) -> bool {
        row.tries > 0
            && row.why != Some(Why::Answer)
            && self.courier().verifies()
            && matches!(self.look_again(row, now), Again::Landed)
    }

    pub(super) fn never_entered(&self, row: &Row, why: Why, tried: Tried) {
        let nothing_typed = why != Why::Answer && !tried.pasted;
        if nothing_typed && typed_command(row.tool, &row.text) {
            let _ = self.inner.ops.store().undo_try(row);
        }
    }

    pub(super) fn landed_before_retry(&mut self, row: &Row, now: i64) -> Option<Option<i64>> {
        let courier = self.courier();
        if row.tries > 0 && courier.verifies() && self.inner.verifier.queued_late(row) {
            let then = Some(OutboxThen::InQueue);
            let moved = self.moved(row, row.state, State::InQueue, None, None, then);
            return Some((!moved).then_some(now + TICK_MS));
        }
        let tried = row.tries > 0 && row.seen_before.is_some() && row.queued_before.is_some();
        if !tried || !courier.verifies() {
            return None;
        }
        let (before, verifier) = (baseline(row), self.inner.verifier.clone());
        let landed = verifier.found_late(row, before);
        if !landed && !row.unsent {
            return None;
        }
        if !landed {
            let since = row.next_ms.unwrap_or(row.updated_ms).max(row.updated_ms);
            match courier.text_left(row) {
                Some(true) => return None,
                None if now < since + UNREADABLE_AFTER_MS => return Some(Some(now + TICK_MS)),
                _ => {}
            }
        }
        let settled = match landed {
            true => Verdict::Sent,
            false => verifier.wait(row, before, (self.inner.clock)()),
        };
        let at = |moved: bool| Some((!moved).then_some(now + TICK_MS));
        match settled {
            Verdict::Sent => at(self.settle(Owed::Found(row.clone()))),
            Verdict::InQueue => {
                let then = Some(OutboxThen::InQueue);
                at(self.moved(row, row.state, State::InQueue, None, None, then))
            }
            Verdict::Unsure => {
                let then = Some(OutboxThen::Unsure);
                let why = Some(Why::NotFound);
                at(self.moved(row, row.state, State::Unsure, why, None, then))
            }
            Verdict::Pending => Some(Some(now + TICK_MS)),
        }
    }

    pub(super) fn left_in_box(&mut self, taken: &Row, note: Option<String>) -> bool {
        self.inner.ops.set_note(&taken.id, note);
        let then = Some(OutboxThen::Box);
        let why = Some(Why::NotCleared);
        self.moved(taken, State::Sending, State::Box, why, None, then)
    }

    pub(super) fn left_unsent(
        &mut self,
        taken: &Row,
        end: &TryEnd,
        note: &Option<String>,
        ended: i64,
    ) -> bool {
        if *end != TryEnd::Failed(Failure::NotSent) || taken.tries > NOT_SENT_RETRIES {
            return false;
        }
        self.inner.ops.set_note(&taken.id, note.clone());
        self.inner.ops.count_failure(&taken.id);
        let _ = self.inner.ops.store().set_unsent(&taken.id, true);
        let next = Some(ended + backoff_ms(taken.tries));
        let (from, to) = (State::Sending, State::Waiting);
        self.moved(taken, from, to, Some(Why::Retry), next, None);
        true
    }
}

#[cfg(test)]
#[path = "retry_tests.rs"]
mod tests;
