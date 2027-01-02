use super::*;
use notchling_engine::outbox::Standing;
use notchling_engine::sessions::fresh::StopId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    Button,
    Card(Option<StopId>),
    Woken(Option<StopId>),
}

const CHANGED_MEANWHILE: &str = "The message changed; try again.";

pub fn passing_refusal(message: &str) -> bool {
    message == NOTHING_TO_RESEND || message == CHANGED_MEANWHILE
}

pub type Resume = Arc<dyn Fn(&Row, Press) -> Result<(), ApiError> + Send + Sync>;

pub type StoppedAt = Arc<dyn Fn(&str) -> Option<StopId> + Send + Sync>;

impl OutboxOps {
    pub fn set_stopped_at(&self, stopped_at: StoppedAt) {
        *lock(&self.stopped_at) = Some(stopped_at);
    }

    pub fn stopped_at(&self, session: &str) -> Option<StopId> {
        let read = lock(&self.stopped_at).clone();
        read.and_then(|read| read(session))
    }

    pub fn count_failure(&self, id: &str) {
        *lock(&self.failures).entry(id.to_string()).or_default() += 1;
    }

    pub fn failures(&self, id: &str) -> u32 {
        lock(&self.failures).get(id).copied().unwrap_or(0)
    }

    pub fn forget_failures(&self, id: &str) {
        lock(&self.failures).remove(id);
    }

    pub fn resend_row(&self, id: &str, shown: &str, press: Press) -> Result<Value, ApiError> {
        let args = json!({"id": id, "clear_box": true, "resume": true});
        self.resend_by(&args, &Whose::User, press, Some(shown))
    }

    pub fn wake_row(&self, id: &str, press: Press) -> Result<bool, ApiError> {
        let row = self.row(&json!({"id": id}))?;
        if self.behind_a_stopped_one(&row)? {
            return Ok(false);
        }
        let resume = lock(&self.resume)
            .clone()
            .ok_or_else(|| failed("Resume isn't available."))?;
        resume(&row, press).map(|()| true)
    }

    pub(super) fn resend(&self, args: &Value, whose: &Whose) -> Result<Value, ApiError> {
        self.resend_by(args, whose, Press::Button, None)
    }

    fn behind_a_stopped_one(&self, row: &Row) -> Result<bool, ApiError> {
        let rows = self
            .store
            .list(Some(&row.session))
            .map_err(|_| save_failed())?;
        Ok(rows
            .iter()
            .any(|other| other.n < row.n && other.state == State::Stopped))
    }

    fn still_says(&self, shown: &Row) -> Result<bool, String> {
        let now = self.store.get(&shown.id)?;
        Ok(now.is_none_or(|now| now.text == shown.text))
    }

    fn restart(&self, row: &Row, clear_box: bool, now: i64) -> Result<Change, String> {
        let held = self.store.get(&row.id)?.and_then(|now| now.hold_ms);
        let meanwhile = held.filter(|_| held != row.hold_ms);
        let done = self
            .store
            .restart(&row.id, &[State::Stopped], clear_box, now)?;
        match (done, meanwhile) {
            (Change::Done, Some(until)) => self.store.hold(&row.id, Some(until), now),
            _ => Ok(done),
        }
    }

    fn resend_by(
        &self,
        args: &Value,
        whose: &Whose,
        press: Press,
        shown: Option<&str>,
    ) -> Result<Value, ApiError> {
        let row = self.row(args)?;
        let standing = row.standing(now_ms());
        if shown.is_some_and(|shown| shown != row.digest() || standing == Standing::Held) {
            return Err(failed(CHANGED_MEANWHILE));
        }
        self.refuse_command(row.tool, &row.text)?;
        self.offer_trust(&row.id);
        let resends = shown.is_none() || standing == Standing::NotSent;
        let (from, clear_box) = match (row.state, row.why) {
            (State::Unsure, _) if resends => (State::Unsure, false),
            (State::Box, _) => {
                if !flag(args, "clear_box") {
                    return Err(bad("The box has other text; clear it to send."));
                }
                (State::Box, true)
            }
            (State::Stopped, _) => {
                if !flag(args, "resume") {
                    return Err(bad("Resume the session to send."));
                }
                if self.behind_a_stopped_one(&row)? {
                    return Err(failed(notchling_locale::chat::outbox_earlier_stopped()));
                }
                let resume = lock(&self.resume)
                    .clone()
                    .ok_or_else(|| failed("Resume isn't available."))?;
                resume(&row, press)?;
                (State::Stopped, row.clear_box)
            }
            (State::Waiting, Some(Why::Retry)) => (State::Waiting, row.clear_box),
            _ => return Err(bad(NOTHING_TO_RESEND)),
        };
        let now = now_ms();
        match self.change(&row.id, whose, || match from {
            _ if shown.is_some() && !self.still_says(&row)? => Ok(Change::Stale),
            State::Stopped => self.restart(&row, clear_box, now),
            _ => self.store.requeue(&row.id, &[from], clear_box, now),
        })? {
            Change::Done => {}
            Change::Busy | Change::Stale => return Err(failed(CHANGED_MEANWHILE)),
            Change::Missing => return Err(bad(NO_MESSAGE)),
        }
        if let Ok(Some(queued)) = self.store.get(&row.id) {
            self.publish_changed(&queued);
        }
        self.wake_session(&row.session);
        Ok(json!({"state": "queued"}))
    }
}
