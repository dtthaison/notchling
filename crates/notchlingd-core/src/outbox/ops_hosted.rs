use super::earlier::MAY_BE_IN;
use super::untyped::Named;
use super::*;
use crate::outbox_runners::{attempt_of, Back};
use notchling_engine::consent::SayPass;
use notchling_engine::contract::WhenSending;
use std::time::{Duration, Instant};

const ROUNDS: usize = 8;
const CLAIM_WAIT: Duration = Duration::from_secs(15);
const PULL_AGAIN: Duration = Duration::from_millis(20);
const NOT_QUEUED: &str = "nothing is queued";
const NOT_YOURS: &str = "That isn't your message.";
const UNSAY_USAGE: &str = "session.unsay takes {\"id\": text, \"outbox\": text}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Gate,
    Send,
    Watch,
    TakeBack,
}

#[derive(Default)]
pub struct Claims {
    owned: HashMap<String, (Owner, u64)>,
    taken: u64,
    waiting: usize,
}

impl Claims {
    fn own(&mut self, id: &str, owner: Owner) {
        self.taken += 1;
        self.owned.insert(id.to_string(), (owner, self.taken));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pull {
    Done,
    NotYet,
    Never,
}

pub trait Flight: Send + Sync {
    fn withdraw(&self, row: &Row) -> Pull;
    fn started(&self, row: &Row) -> bool;
    fn pullable(&self, row: &Row) -> bool;
}

pub struct Claim<'a> {
    ops: &'a OutboxOps,
    id: String,
    withdrawn: bool,
}

impl Claim<'_> {
    pub fn sending(&self) {
        if let Some(owned) = lock(&self.ops.claims).owned.get_mut(&self.id) {
            owned.0 = Owner::Send;
        }
        self.ops.claim_freed.notify_all();
    }
}

impl Drop for Claim<'_> {
    fn drop(&mut self) {
        lock(&self.ops.claims).owned.remove(&self.id);
        self.ops.claim_freed.notify_all();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Queue,
    Row,
    Said,
    Granted,
}

impl Reach {
    fn named(self) -> Named<'static> {
        match self {
            Reach::Queue => Named::Whole,
            Reach::Row | Reach::Said | Reach::Granted => Named::Id,
        }
    }
}

#[derive(Clone, Copy)]
enum Shown<'a> {
    Any,
    Words(&'a str),
    Digest(&'a str),
}

impl<'a> Shown<'a> {
    fn named(self, whole: Named<'a>) -> Named<'a> {
        match self {
            Shown::Words(words) => Named::Words(words),
            Shown::Any | Shown::Digest(_) => whole,
        }
    }

    fn is(self, row: &Row) -> bool {
        let digest = || notchling_engine::bridge::net::crypto::sha256_hex(row.text.as_bytes());
        match self {
            Shown::Any => true,
            Shown::Words(words) => words == row.text,
            Shown::Digest(shown) => shown == digest(),
        }
    }
}

enum Tried {
    Removed,
    Missing,
    Parked,
    Stale,
}

pub(crate) fn take_back_held(
    outbox: Option<&Arc<OutboxOps>>,
    id: &str,
) -> Result<Option<Value>, ApiError> {
    let Some(tool) = super::tool_of(id) else {
        return Ok(None);
    };
    let holds = tool.holds_until_start();
    let Some(outbox) = outbox else {
        return match holds {
            true => Err(bad("the outbox isn't running")),
            false => Ok(None),
        };
    };
    if !holds && outbox.newest_waiting(&outbox.key_of(id))?.is_none() {
        return Ok(None);
    }
    outbox.take_back_latest(id).map(Some)
}

pub(super) fn held_until_it_starts(row: &Row) -> bool {
    row.tool.holds_until_start()
}

fn waits_here(row: &Row) -> bool {
    match held_until_it_starts(row) {
        true => !matches!(
            row.state,
            State::Box | State::Stopped | State::Gone | State::Unsure
        ),
        false => matches!(row.state, State::Queued | State::Waiting | State::Sending),
    }
}

impl OutboxOps {
    pub fn claim(&self, id: &str, owner: Owner) -> Option<Claim<'_>> {
        let mut claims = lock(&self.claims);
        if claims.owned.contains_key(id) {
            return None;
        }
        claims.own(id, owner);
        Some(Claim {
            ops: self,
            id: id.to_string(),
            withdrawn: false,
        })
    }

    pub(crate) fn claim_row(&self, row: &Row, owner: Owner) -> Option<Option<Claim<'_>>> {
        match held_until_it_starts(row) {
            true => self.claim(&row.id, owner).map(Some),
            false => Some(None),
        }
    }

    fn claim_to_take_back(&self, id: &str) -> Result<Option<Claim<'_>>, ApiError> {
        self.claim_within(id, CLAIM_WAIT)
    }

    pub fn claim_within(&self, id: &str, wait: Duration) -> Result<Option<Claim<'_>>, ApiError> {
        let deadline = Instant::now() + wait;
        let mut claims = lock(&self.claims);
        let mut withdrawn = None;
        loop {
            let mut pause = None;
            match claims.owned.get(id).copied() {
                None => {
                    claims.own(id, Owner::TakeBack);
                    return Ok(Some(Claim {
                        ops: self,
                        id: id.to_string(),
                        withdrawn: withdrawn.is_some(),
                    }));
                }
                Some((Owner::Send, sent)) if withdrawn != Some(sent) => {
                    drop(claims);
                    let pulled = self.withdraw_sending(id)?;
                    claims = lock(&self.claims);
                    if pulled {
                        withdrawn = Some(sent);
                        continue;
                    }
                    pause = Some(PULL_AGAIN);
                }
                Some(_) => {}
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                drop(claims);
                return match self.store.get(id) {
                    Ok(Some(row)) if row.state == State::InQueue => Err(failed(IN_QUEUE)),
                    Ok(Some(row)) if row.state == State::Sending => Err(self.mid_send(&row)),
                    Ok(Some(_)) => Err(failed(BUSY)),
                    Ok(None) => Ok(None),
                    Err(_) => Err(save_failed()),
                };
            }
            claims.waiting += 1;
            self.claim_freed.notify_all();
            let nap = pause.map_or(left, |pause| left.min(pause));
            let waited = self.claim_freed.wait_timeout(claims, nap);
            claims = waited.unwrap_or_else(|e| e.into_inner()).0;
            claims.waiting -= 1;
        }
    }

    fn withdraw_sending(&self, id: &str) -> Result<bool, ApiError> {
        let Some(row) = self.store.get(id).map_err(|_| save_failed())? else {
            return Ok(true);
        };
        match self.withdraw(&row) {
            Pull::Done => Ok(true),
            Pull::NotYet => Ok(false),
            Pull::Never => Err(self.mid_send(&row)),
        }
    }

    pub fn set_agy_flight(&self, flight: Arc<dyn Flight>) {
        let _ = self.agy_flight.set(flight);
    }

    fn flight(&self, row: &Row) -> Option<&Arc<dyn Flight>> {
        match row.tool.when_sending() {
            WhenSending::Committed | WhenSending::UntilTyped => None,
            WhenSending::LoadsFirst => self.agy_flight.get(),
        }
    }

    pub(crate) fn withdraw(&self, row: &Row) -> Pull {
        self.flight(row)
            .map_or(Pull::Never, |flight| flight.withdraw(row))
    }

    pub(crate) fn mid_send(&self, row: &Row) -> ApiError {
        match self.flight(row).is_some_and(|flight| flight.started(row)) {
            true => started(),
            false => failed(BEING_SENT),
        }
    }

    pub(crate) fn can_take_back(&self, row: &Row) -> bool {
        if self.waits_for_its_session(row) {
            return true;
        }
        let sending = row.state == State::Sending
            && matches!(
                lock(&self.claims).owned.get(&row.id),
                Some((Owner::Send, _))
            );
        sending && self.flight(row).is_some_and(|flight| flight.pullable(row))
    }

    pub fn republish_picked(&self, jobs: &[String]) {
        for row in self.store.sending().unwrap_or_default() {
            if jobs.contains(&attempt_of(&row)) {
                self.publish_changed(&row);
            }
        }
    }

    #[cfg(any(test, feature = "testkit"))]
    pub fn until_a_take_back_waits(&self, wait: Duration) -> bool {
        let deadline = Instant::now() + wait;
        let mut claims = lock(&self.claims);
        while claims.waiting == 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            let waited = self.claim_freed.wait_timeout(claims, left);
            claims = waited.unwrap_or_else(|e| e.into_inner()).0;
        }
        true
    }

    fn host_back(&self, row: &Row) -> Result<Back, ApiError> {
        let Some(host) = self.notchling.get() else {
            return Ok(Back::Absent);
        };
        let id = row
            .session
            .strip_prefix("notchling:")
            .unwrap_or(&row.session);
        host.take_back(id, &row.id)
    }

    fn retract(&self, id: &str, reach: Reach) -> Result<Tried, ApiError> {
        self.retract_if(id, reach, Shown::Any)
    }

    pub(super) fn take_back_shown(&self, id: &str, shown: &str) -> Result<bool, ApiError> {
        for _ in 0..ROUNDS {
            match self.retract_if(id, Reach::Row, Shown::Digest(shown))? {
                Tried::Removed => return Ok(true),
                Tried::Parked => return Ok(false),
                Tried::Missing => return Err(failed(CHANGED)),
                Tried::Stale => {}
            }
        }
        Err(failed(CHANGED))
    }

    fn retract_if(&self, id: &str, reach: Reach, shown: Shown<'_>) -> Result<Tried, ApiError> {
        let Some(claim) = self.claim_to_take_back(id)? else {
            return Ok(Tried::Missing);
        };
        if reach != Reach::Granted {
            self.settles_earlier(id, shown.named(Named::Whole))?;
        }
        let named = match shown {
            Shown::Any => claim.withdrawn.then(|| reach.named()),
            Shown::Words(words) => Some(Named::Words(words)),
            Shown::Digest(_) => None,
        };
        if let Some(named) = named {
            self.part_waiting(id, named)?;
        }
        self.retract_claimed(id, reach, shown)
    }

    fn retract_claimed(&self, id: &str, reach: Reach, shown: Shown<'_>) -> Result<Tried, ApiError> {
        let Some(mut row) = self.store.get(id).map_err(|_| save_failed())? else {
            return Ok(Tried::Missing);
        };
        if !shown.is(&row) {
            return Err(failed(CHANGED));
        }
        let granted = reach == Reach::Granted;
        if granted && self.pass(&row)? != SayPass::Over {
            return Ok(Tried::Parked);
        }
        if row.state == State::Sending {
            let named = match shown {
                Shown::Any => reach.named(),
                Shown::Words(_) | Shown::Digest(_) => Named::Words(&row.text),
            };
            if self.pull_untyped(id, named)? {
                if !granted {
                    self.settles_earlier(id, Named::Whole)?;
                }
                match self.store.get(id).map_err(|_| save_failed())? {
                    Some(pulled) => row = pulled,
                    None => return Ok(Tried::Missing),
                }
            }
        }
        if granted && row.copy_may_be_in() {
            self.settles_earlier(id, Named::Whole)?;
            match self.store.get(id).map_err(|_| save_failed())? {
                Some(settled) => row = settled,
                None => return Ok(Tried::Missing),
            }
        }
        let hosted = is_notchling_row(&row.session) && row.state != State::Unsure;
        let queued = matches!(row.state, State::Queued | State::Waiting | State::InQueue);
        match row.state {
            State::Sending => return Err(self.mid_send(&row)),
            State::Unsure if reach == Reach::Said => return Err(failed(MAY_BE_IN)),
            State::Unsure if !granted => return Ok(Tried::Parked),
            State::InQueue if !hosted => return Err(failed(IN_QUEUE)),
            _ if !queued && reach == Reach::Queue => return Ok(Tried::Parked),
            _ => {}
        }
        if hosted && (row.handed || row.state == State::InQueue) {
            let strict = queued || reach == Reach::Said;
            if self.host_back(&row)? == Back::Delivered && strict {
                return Err(started());
            }
        }
        match self.store.remove_unmoved(&row).map_err(|_| save_failed())? {
            Change::Done => {}
            Change::Missing => return Ok(Tried::Missing),
            Change::Stale | Change::Busy => return Ok(Tried::Stale),
        }
        self.publish_removed(&row.id, &row.session, "removed");
        self.emit_then(&row, OutboxThen::Removed);
        self.wake_session(&row.session);
        Ok(Tried::Removed)
    }

    fn newest_waiting(&self, key: &str) -> Result<Option<Row>, ApiError> {
        let rows = self.store.list(Some(key)).map_err(|_| save_failed())?;
        Ok(rows.into_iter().rev().find(waits_here))
    }

    pub fn take_back_latest(&self, id: &str) -> Result<Value, ApiError> {
        let key = self.key_of(id);
        for _ in 0..ROUNDS {
            let Some(newest) = self.newest_waiting(&key)? else {
                return Err(bad(NOT_QUEUED));
            };
            if let Tried::Removed = self.retract(&newest.id, Reach::Queue)? {
                return Ok(json!({"taken": true}));
            }
        }
        Err(failed(CHANGED))
    }

    pub(super) fn drop_granted(&self, row: &Row) -> Result<bool, ApiError> {
        self.take_back_row(row, Reach::Granted, Shown::Any)
    }

    pub(super) fn drop_claimed(&self, row: &Row) -> Result<(), ApiError> {
        match self.retract_claimed(&row.id, Reach::Granted, Shown::Any)? {
            Tried::Stale => Err(failed(CHANGED)),
            _ => Ok(()),
        }
    }

    fn take_back_row(&self, row: &Row, reach: Reach, shown: Shown<'_>) -> Result<bool, ApiError> {
        for _ in 0..ROUNDS {
            match self.retract_if(&row.id, reach, shown)? {
                Tried::Removed => return Ok(true),
                Tried::Missing => return Err(bad(NO_MESSAGE)),
                Tried::Parked => return Ok(false),
                Tried::Stale => {}
            }
        }
        Err(failed(CHANGED))
    }

    pub(super) fn claim_to_hold(&self, row: &Row, on: bool) -> Result<Option<Claim<'_>>, ApiError> {
        if !on || row.state != State::Sending || !held_until_it_starts(row) {
            return Ok(None);
        }
        let Some(claim) = self.claim_to_take_back(&row.id)? else {
            return Err(bad(NO_MESSAGE));
        };
        if claim.withdrawn {
            self.part_waiting(&row.id, Named::Id)?;
        }
        Ok(Some(claim))
    }

    pub(super) fn claim_to_edit(
        &self,
        row: &Row,
        from: Option<&str>,
    ) -> Result<(Option<Claim<'_>>, bool), ApiError> {
        if !held_until_it_starts(row) {
            return Ok((None, false));
        }
        let Some(claim) = self.claim_to_take_back(&row.id)? else {
            return Err(bad(NO_MESSAGE));
        };
        if claim.withdrawn {
            self.part_waiting(&row.id, Named::by(from))?;
        }
        let Some(now) = self.store.get(&row.id).map_err(|_| save_failed())? else {
            return Err(bad(NO_MESSAGE));
        };
        let parked = matches!(now.state, State::Box | State::Stopped | State::Gone);
        let open = parked || matches!(now.state, State::Queued | State::Waiting);
        if !open || !now.handed || !is_notchling_row(&now.session) {
            return Ok((Some(claim), false));
        }
        if from.is_some_and(|from| from != now.text) {
            return Err(failed(CHANGED));
        }
        if self.host_back(&now)? == Back::Delivered {
            return Err(started());
        }
        Ok((Some(claim), true))
    }

    pub(super) fn remove_row(
        &self,
        row: &Row,
        from: Option<&str>,
        marked: bool,
    ) -> Result<Value, ApiError> {
        let from = from.filter(|_| !marked);
        let shown = from.map_or(Shown::Any, Shown::Words);
        if held_until_it_starts(row) && !marked && self.take_back_row(row, Reach::Row, shown)? {
            return Ok(json!({"removed": true}));
        }
        let only = marked.then_some(State::Unsure);
        let remove = || match from {
            Some(words) => self.store.remove_words(&row.id, words),
            None => self.store.remove_when(&row.id, only),
        };
        if !marked {
            self.settles_earlier(&row.id, Named::by(from))?;
        }
        let mut removed = remove().map_err(|_| save_failed())?;
        let again = match removed.0 {
            Change::Busy => self.pull_untyped(&row.id, Named::by(from))?,
            Change::Stale if from.is_some() => self.part_waiting(&row.id, Named::by(from))?,
            _ => false,
        };
        if again {
            self.settles_earlier(&row.id, Named::by(from))?;
            removed = remove().map_err(|_| save_failed())?;
        }
        match removed {
            (Change::Done, _) => {}
            (Change::Busy, _) => return Err(self.busy_refusal(&row.id)),
            (Change::Missing, _) => return Err(bad(NO_MESSAGE)),
            (Change::Stale, _) => return Err(failed(CHANGED)),
        }
        if marked {
            self.publish_removed(&row.id, &row.session, "sent");
            self.emit_then(row, OutboxThen::MarkedSent);
        } else {
            self.publish_removed(&row.id, &row.session, "removed");
            self.emit_then(row, OutboxThen::Removed);
        }
        self.wake_session(&row.session);
        Ok(json!({"removed": true}))
    }

    pub(super) fn unsay(&self, args: &Value) -> Result<Value, ApiError> {
        let (Ok(id), Ok(outbox)) = (text_arg(args, "id"), text_arg(args, "outbox")) else {
            return Err(bad(UNSAY_USAGE));
        };
        let me = bound_identity()
            .filter(|who| who.verified)
            .and_then(|who| who.session)
            .ok_or_else(|| bad("Only a session can take back its own message."))?;
        let row = self
            .store
            .get(outbox)
            .map_err(|_| save_failed())?
            .filter(|row| row.session == self.key_of(id))
            .ok_or_else(|| bad(NO_MESSAGE))?;
        let own = row
            .options
            .as_ref()
            .and_then(|o| o.get("by"))
            .and_then(Value::as_str);
        if own != Some(me.as_str()) {
            return Err(forbidden(NOT_YOURS));
        }
        self.unsay_row(&row)
    }

    pub fn unsay_row(&self, row: &Row) -> Result<Value, ApiError> {
        if row.state == State::Unsure {
            return Err(failed(MAY_BE_IN));
        }
        match self.take_back_row(row, Reach::Said, Shown::Any)? {
            true => Ok(json!({"unsaid": true})),
            false => Err(failed(CHANGED)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ahead {
    Nothing,
    Message,
    InQueue,
    Stuck,
}

impl OutboxOps {
    pub fn send_awaited(&self, args: &SendArgs) -> Result<Row, ApiError> {
        self.send_as(args, true)
    }

    pub fn on_user_message(&self, heard: Wake) {
        let _ = self.user_message.set(heard);
    }

    pub(super) fn told_by_user(&self, args: &SendArgs) {
        if let Some(heard) = self.user_message.get().filter(|_| args.via != Via::Agent) {
            heard(&args.id);
        }
    }

    pub fn ahead(&self, id: &str) -> Ahead {
        let head = foreign_key(id).map(|key| self.store.head(&key));
        match head {
            Some(Ok(None)) => Ahead::Nothing,
            Some(Ok(Some(row))) => match row.state {
                State::Queued | State::Waiting | State::Sending => Ahead::Message,
                State::InQueue => Ahead::InQueue,
                _ => Ahead::Stuck,
            },
            _ => Ahead::Stuck,
        }
    }
}
