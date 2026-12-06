use self::retry::ignored_command;
use crate::acting::Acting;
use crate::outbox_courier::{real_clock, Clock, Courier, Refuse};
use crate::outbox_login::hold;
use crate::outbox_ops::{OutboxOps, Wake};
use notchling_engine::outbox::{
    after, forgiven, gate, idle_at_prompt, recount, After, Anchor, Facts, Gate, Job, QueuedVerdict,
    Row, State, Tool, TryEnd, Verdict, Why, ATTACH_IDLE_MS, GONE_RECHECK_MS, POSTMEN_MAX,
    TURN_SETTLE_MS,
};
use notchling_engine::reply::exec::Failure;
use notchling_engine::transcript::sent::Seen;
use notchling_events::kinds::agents::OutboxThen;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

pub const TICK_MS: i64 = 1_000;
pub const UNSURE_LOOK_EVERY_MS: i64 = 5_000;
pub const UNSURE_LOOK_FOR_MS: i64 = 600_000;
const LAND_TRIES: u32 = 3;
const LAND_BACKOFF_MS: u64 = 40;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Baseline {
    pub seen: Seen,
    pub anchor: Option<Anchor>,
}

pub trait Verifier: Send + Sync {
    fn seen(&self, row: &Row) -> Baseline;
    fn wait(&self, row: &Row, before: Seen, entered_ms: i64) -> Verdict;
    fn watch(&self, row: &Row, before: Seen, now_ms: i64) -> QueuedVerdict;
    fn next_look_ms(&self, row: &Row) -> Option<i64>;
    fn looks_again(&self) -> bool {
        false
    }
    fn found_late(&self, _row: &Row, _before: Seen) -> bool {
        false
    }
    fn forget(&self, _id: &str) {}
    fn close(&self) {}
}

pub struct Couriers {
    pub claude: Arc<dyn Courier>,
    pub codex: Arc<dyn Courier>,
    pub antigravity: Arc<dyn Courier>,
    pub notchling: Arc<dyn Courier>,
}

impl Couriers {
    pub fn claude_only(claude: Arc<dyn Courier>) -> Couriers {
        Couriers {
            claude,
            codex: Arc::new(Refuse),
            antigravity: Arc::new(Refuse),
            notchling: Arc::new(Refuse),
        }
    }

    fn of(&self, tool: Tool) -> &Arc<dyn Courier> {
        match tool {
            Tool::Claude => &self.claude,
            Tool::Codex => &self.codex,
            Tool::Antigravity => &self.antigravity,
            Tool::Notchling => &self.notchling,
        }
    }
}

enum Msg {
    Wake,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    At(i64),
    Done,
}

enum Again {
    Landed,
    At(i64),
    Never,
}

struct Running {
    tx: Sender<Msg>,
    handle: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct Registry {
    running: HashMap<String, Running>,
    pending: Vec<String>,
    begun: bool,
    stopped: bool,
}

struct Inner {
    ops: Arc<OutboxOps>,
    couriers: Couriers,
    verifier: Arc<dyn Verifier>,
    acting: Arc<Acting>,
    clock: Clock,
    registry: Mutex<Registry>,
    stopped: AtomicBool,
}

impl Inner {
    fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}

#[derive(Clone)]
pub struct Postmen {
    inner: Arc<Inner>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Postmen {
    pub fn start(
        ops: Arc<OutboxOps>,
        couriers: Couriers,
        verifier: Arc<dyn Verifier>,
        acting: Arc<Acting>,
    ) -> Postmen {
        let postmen = Postmen::build(ops, couriers, verifier, acting, real_clock());
        postmen.begin();
        postmen
    }

    pub fn build(
        ops: Arc<OutboxOps>,
        couriers: Couriers,
        verifier: Arc<dyn Verifier>,
        acting: Arc<Acting>,
        clock: Clock,
    ) -> Postmen {
        let forgetting = verifier.clone();
        ops.set_forget(Arc::new(move |id| forgetting.forget(id)));
        Postmen {
            inner: Arc::new(Inner {
                ops,
                couriers,
                verifier,
                acting,
                clock,
                registry: Mutex::new(Registry::default()),
                stopped: AtomicBool::new(false),
            }),
        }
    }

    pub fn begin(&self) {
        {
            let mut registry = lock(&self.inner.registry);
            if registry.begun || registry.stopped {
                return;
            }
            registry.begun = true;
        }
        let weak = Arc::downgrade(&self.inner);
        self.inner.acting.watch(Arc::new(move |on| {
            if let Some(inner) = weak.upgrade() {
                match on {
                    true => Postmen { inner }.wake_all(),
                    false => Postmen { inner }.wake_running(),
                }
            }
        }));
        self.wake_all();
    }

    pub fn waker(&self) -> Wake {
        let weak: Weak<Inner> = Arc::downgrade(&self.inner);
        Arc::new(move |session| {
            if let Some(inner) = weak.upgrade() {
                Postmen { inner }.wake(session);
            }
        })
    }

    pub fn wake(&self, session: &str) {
        let mut registry = lock(&self.inner.registry);
        if !registry.begun || registry.stopped {
            return;
        }
        if let Some(running) = registry.running.get(session) {
            let _ = running.tx.send(Msg::Wake);
            return;
        }
        if registry.running.len() < POSTMEN_MAX {
            self.spawn(&mut registry, session);
        } else if !registry.pending.iter().any(|s| s == session) {
            registry.pending.push(session.to_string());
        }
    }

    fn wake_running(&self) {
        let registry = lock(&self.inner.registry);
        for running in registry.running.values() {
            let _ = running.tx.send(Msg::Wake);
        }
    }

    pub fn wake_all(&self) {
        let sessions = self.inner.ops.store().sessions().unwrap_or_default();
        for session in sessions {
            self.wake(&session);
        }
    }

    pub fn stop(&self) {
        self.inner.stopped.store(true, Ordering::SeqCst);
        self.inner.couriers.stop();
        self.inner.verifier.close();
        let all: Vec<Running> = {
            let mut registry = lock(&self.inner.registry);
            registry.stopped = true;
            registry.pending.clear();
            registry.running.drain().map(|(_, r)| r).collect()
        };
        for running in &all {
            let _ = running.tx.send(Msg::Stop);
        }
        for running in all {
            if let Some(handle) = running.handle {
                let _ = handle.join();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn running(&self) -> usize {
        lock(&self.inner.registry).running.len()
    }

    #[cfg(test)]
    pub(crate) fn postman(&self, session: &str) -> Postman {
        Postman::new(self.inner.clone(), session)
    }

    fn spawn(&self, registry: &mut Registry, session: &str) {
        let (tx, rx) = channel();
        let inner = self.inner.clone();
        let name = session.to_string();
        let spawned = std::thread::Builder::new()
            .name("notchling-postman".into())
            .spawn(move || run(inner, name, rx));
        if let Ok(handle) = spawned {
            registry.running.insert(
                session.to_string(),
                Running {
                    tx,
                    handle: Some(handle),
                },
            );
        }
    }
}

fn run(inner: Arc<Inner>, session: String, rx: Receiver<Msg>) {
    let mut postman = Postman::new(inner.clone(), &session);
    loop {
        match postman.pass((inner.clock)()) {
            Next::At(at) => {
                let wait = (at - (inner.clock)()).clamp(0, TICK_MS);
                match rx.recv_timeout(Duration::from_millis(wait as u64)) {
                    Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                    Ok(Msg::Wake) | Err(RecvTimeoutError::Timeout) => {}
                }
                if inner.stopped() {
                    break;
                }
            }
            Next::Done => {
                postman.end();
                if finish(&inner, &session, &rx) {
                    return;
                }
            }
        }
    }
    postman.end();
}

fn finish(inner: &Arc<Inner>, session: &str, rx: &Receiver<Msg>) -> bool {
    if inner.stopped() {
        return true;
    }
    let mut registry = lock(&inner.registry);
    match rx.try_recv() {
        Ok(Msg::Wake) => return false,
        Ok(Msg::Stop) | Err(TryRecvError::Disconnected) | Err(TryRecvError::Empty) => {}
    }
    if registry.stopped {
        return true;
    }
    registry.running.remove(session);
    let postmen = Postmen {
        inner: inner.clone(),
    };
    while registry.running.len() < POSTMEN_MAX && !registry.pending.is_empty() {
        let next = registry.pending.remove(0);
        if !registry.running.contains_key(&next) {
            postmen.spawn(&mut registry, &next);
        }
    }
    true
}

enum Owed {
    Sent(Row),
    Found(Row),
    Moved(Move),
}

fn earliest(a: Option<i64>, b: Option<i64>) -> Option<i64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

struct Calm {
    id: String,
    unsure_ms: i64,
    since: i64,
    last: i64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Early {
    Stepped,
    Waits,
    Alone,
}

struct Move {
    row: Row,
    from: State,
    to: State,
    why: Option<Why>,
    next_ms: Option<i64>,
    then: Option<OutboxThen>,
}

pub(crate) struct Postman {
    inner: Arc<Inner>,
    session: String,
    attach_until: Option<i64>,
    gone_checked: Option<i64>,
    courier: Option<Arc<dyn Courier>>,
    owed: Option<Owed>,
    cut_short: Option<String>,
    looked: HashMap<String, (i64, i64)>,
    aside_timer: Option<i64>,
    idle_since: Option<Calm>,
}

fn baseline(row: &Row) -> Seen {
    let count = |n: Option<i64>| n.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
    Seen {
        taken: count(row.seen_before),
        enqueued: count(row.queued_before),
    }
}

impl Postman {
    fn new(inner: Arc<Inner>, session: &str) -> Postman {
        Postman {
            inner,
            session: session.to_string(),
            attach_until: None,
            gone_checked: None,
            courier: None,
            owed: None,
            cut_short: None,
            looked: HashMap::new(),
            aside_timer: None,
            idle_since: None,
        }
    }

    pub(crate) fn pass(&mut self, now: i64) -> Next {
        loop {
            if !self.inner.acting.is_on() || self.inner.stopped() {
                return self.end();
            }
            if let Some(owed) = self.owed.take() {
                if !self.land(owed) {
                    return self.rest(now, Some(now + TICK_MS));
                }
            }
            let holds = self.release_holds(now);
            self.prune_looked();
            let aside = self.look_aside(now);
            self.aside_timer = earliest(holds, aside);
            let row = match self.inner.ops.store().head(&self.session) {
                Ok(Some(row)) => row,
                Ok(None) => {
                    self.idle_since = None;
                    return self.rest(now, None);
                }
                Err(_) => return self.rest(now, Some(now + TICK_MS)),
            };
            if row.state != State::Unsure {
                self.idle_since = None;
            }
            self.courier = Some(self.inner.couriers.of(row.tool).clone());
            let timer = match row.state {
                State::Sending if self.cut_short.as_deref() != Some(row.id.as_str()) => {
                    self.orphan(&row, now)
                }
                State::Unsure => {
                    if self.step_aside(&row, now) {
                        self.idle_since = None;
                        continue;
                    }
                    let looked = self.look_again(&row, now);
                    if matches!(looked, Again::Landed) {
                        self.idle_since = None;
                        continue;
                    }
                    let early = self.early_aside(&row, now);
                    if early == Early::Stepped {
                        continue;
                    }
                    let timer = match looked {
                        Again::Landed => None,
                        Again::At(at) => Some(earliest(Some(at), row.aside_at_ms).unwrap_or(at)),
                        Again::Never => match row.aside_at_ms {
                            Some(at) => Some(at),
                            None => return self.rest(now, None),
                        },
                    };
                    match early {
                        Early::Waits => earliest(timer, Some(now + TICK_MS)),
                        _ => timer,
                    }
                }
                State::Box | State::Stopped | State::Sending => return self.rest(now, None),
                State::Gone => self.recheck_gone(&row, now),
                State::InQueue => match self.watch(&row, now) {
                    Some(at) if row.tool == Tool::Notchling => {
                        Some(self.steer_past(now).map_or(at, |steer| at.min(steer)))
                    }
                    other => other,
                },
                State::Queued | State::Waiting => match row.hold_ms.filter(|until| *until > now) {
                    Some(until) => return self.rest(now, Some(until)),
                    None => self.gate(&row, now),
                },
            };
            if let Some(at) = timer {
                return self.rest(now, Some(at));
            }
        }
    }

    pub(crate) fn end(&mut self) -> Next {
        self.close_attach();
        if let Some(owed) = self.owed.take() {
            self.land(owed);
        }
        Next::Done
    }

    fn orphan(&mut self, row: &Row, now: i64) -> Option<i64> {
        match self.inner.ops.settle_sending(row, now) {
            true => None,
            false => Some(now + TICK_MS),
        }
    }

    pub(crate) fn close_attach(&mut self) {
        if self.attach_until.take().is_some() {
            if let Some(courier) = &self.courier {
                courier.close(&self.session);
            }
        }
    }

    fn rest(&mut self, now: i64, timer: Option<i64>) -> Next {
        let mut next = earliest(timer, self.aside_timer);
        if let Some(until) = self.attach_until {
            if now >= until {
                self.close_attach();
            } else {
                next = Some(next.map_or(until, |t| t.min(until)));
            }
        }
        match next {
            Some(at) => Next::At(at.max(now + 1)),
            None => Next::Done,
        }
    }

    fn courier(&self) -> Arc<dyn Courier> {
        self.courier
            .clone()
            .unwrap_or_else(|| self.inner.couriers.claude.clone())
    }

    fn release_holds(&mut self, now: i64) -> Option<i64> {
        let store = self.inner.ops.store();
        let (released, next) = store.release_holds(&self.session, now).ok()?;
        for id in released {
            self.publish(&id);
        }
        next
    }

    fn step_aside(&mut self, row: &Row, now: i64) -> bool {
        if !row.aside_at_ms.is_some_and(|at| now >= at) {
            return false;
        }
        match self.inner.ops.store().step_aside(&row.id, now) {
            Ok(true) => {
                self.publish(&row.id);
                self.inner.ops.emit_then(row, OutboxThen::Aside);
                true
            }
            _ => false,
        }
    }

    fn early_aside(&mut self, row: &Row, now: i64) -> Early {
        if row.aside_at_ms.is_none() || row.aside_ms.is_some() {
            return Early::Alone;
        }
        let store = self.inner.ops.store();
        let behind = store.list(Some(&self.session)).is_ok_and(|rows| {
            rows.iter().any(|r| {
                matches!(r.state, State::Queued | State::Waiting)
                    && r.hold_ms.is_none_or(|until| until <= now)
                    && r.next_ms.is_none_or(|next| next <= now)
            })
        });
        if !behind {
            self.idle_since = None;
            return Early::Alone;
        }
        let facts = self.courier().facts(row, now);
        if !idle_at_prompt(&facts) {
            self.idle_since = None;
            return Early::Waits;
        }
        let calm = match self.idle_since.take() {
            Some(calm)
                if calm.id == row.id
                    && calm.unsure_ms == row.updated_ms
                    && now - calm.last <= 2 * TICK_MS =>
            {
                Calm { last: now, ..calm }
            }
            _ => Calm {
                id: row.id.clone(),
                unsure_ms: row.updated_ms,
                since: now,
                last: now,
            },
        };
        let settled = now - calm.since >= TURN_SETTLE_MS && now - row.updated_ms >= TURN_SETTLE_MS;
        if !settled {
            self.idle_since = Some(calm);
            return Early::Waits;
        }
        self.idle_since = None;
        match store.step_aside_now(&row.id, now) {
            Ok(true) => {
                self.publish(&row.id);
                self.inner.ops.emit_then(row, OutboxThen::Aside);
                Early::Stepped
            }
            Ok(false) => Early::Stepped,
            Err(_) => Early::Waits,
        }
    }

    fn prune_looked(&mut self) {
        if self.looked.is_empty() {
            return;
        }
        let Ok(rows) = self.inner.ops.store().list(Some(&self.session)) else {
            return;
        };
        self.looked
            .retain(|id, _| rows.iter().any(|row| row.id == *id));
    }

    fn look_aside(&mut self, now: i64) -> Option<i64> {
        if !self.inner.verifier.looks_again() {
            return None;
        }
        let rows = self.inner.ops.store().aside(&self.session).ok()?;
        let mut timer: Option<i64> = None;
        for row in rows {
            if let Again::At(at) = self.look_again(&row, now) {
                timer = earliest(timer, Some(at));
            }
        }
        timer
    }

    fn look_again(&mut self, row: &Row, now: i64) -> Again {
        if !self.inner.verifier.looks_again()
            || row.seen_before.is_none()
            || row.queued_before.is_none()
        {
            return Again::Never;
        }
        let last = self
            .looked
            .get(&row.id)
            .filter(|(updated, _)| *updated == row.updated_ms)
            .map(|(_, at)| *at);
        let due = last.unwrap_or(row.updated_ms) + UNSURE_LOOK_EVERY_MS;
        if now < due {
            return Again::At(due);
        }
        if last.is_some() && now - row.updated_ms >= UNSURE_LOOK_FOR_MS {
            return Again::Never;
        }
        self.looked.insert(row.id.clone(), (row.updated_ms, now));
        if !self.inner.verifier.found_late(row, baseline(row)) {
            return Again::At(now + UNSURE_LOOK_EVERY_MS);
        }
        match self.settle(Owed::Found(row.clone())) {
            true => Again::Landed,
            false => Again::At(now + TICK_MS),
        }
    }

    fn recheck_gone(&mut self, row: &Row, now: i64) -> Option<i64> {
        if let Some(at) = self.gone_checked.filter(|at| now - at < GONE_RECHECK_MS) {
            return Some(at + GONE_RECHECK_MS);
        }
        self.gone_checked = Some(now);
        let facts = self.courier().facts(row, now);
        if matches!(facts.job, Job::Missing { .. }) {
            return Some(now + GONE_RECHECK_MS);
        }
        let store = self.inner.ops.store();
        if store
            .requeue(&row.id, &[State::Gone], row.clear_box, now)
            .is_err()
        {
            return Some(now + TICK_MS);
        }
        self.gone_checked = None;
        self.publish(&row.id);
        None
    }

    fn steer_past(&mut self, now: i64) -> Option<i64> {
        let rows = self.inner.ops.store().list(Some(&self.session)).ok()?;
        let steer = rows.into_iter().find(|row| {
            row.tool == Tool::Notchling
                && matches!(row.state, State::Queued | State::Waiting)
                && row.hold_ms.is_none_or(|until| until <= now)
                && row
                    .options
                    .as_ref()
                    .and_then(|options| options.get("delivery"))
                    .and_then(|delivery| delivery.as_str())
                    == Some("steer")
        })?;
        self.gate(&steer, now)
    }

    fn watch(&mut self, row: &Row, now: i64) -> Option<i64> {
        let ops = self.inner.ops.clone();
        let _hold = match row.tool {
            Tool::Notchling => match ops.hold_hosted(&row.id) {
                Some(hold) => Some(hold),
                None => return Some(now + TICK_MS),
            },
            _ => None,
        };
        match self.inner.ops.store().get(&row.id) {
            Ok(Some(current)) if current.state == State::InQueue => {}
            Ok(_) => return None,
            Err(_) => return Some(now + TICK_MS),
        }
        let verifier = &self.inner.verifier;
        match verifier.watch(row, baseline(row), now) {
            QueuedVerdict::Sent => {
                self.sent(row);
                None
            }
            QueuedVerdict::Unsure => {
                self.moved(
                    row,
                    State::InQueue,
                    State::Unsure,
                    Some(Why::Dropped),
                    None,
                    Some(OutboxThen::Unsure),
                );
                None
            }
            QueuedVerdict::Stay => {
                let tick = now + TICK_MS;
                Some(verifier.next_look_ms(row).map_or(tick, |at| at.min(tick)))
            }
        }
    }

    fn gate(&mut self, row: &Row, now: i64) -> Option<i64> {
        let facts = self.courier().facts(row, now);
        let now = (self.inner.clock)().max(now);
        let facts = Facts {
            now_ms: now,
            ..facts
        };
        let read_again = match self.inner.ops.store().get(&row.id) {
            Ok(Some(after)) if after.unmoved_since(row) => after,
            Ok(_) => return None,
            Err(_) => return Some(now + TICK_MS),
        };
        let row = &read_again;
        let counted = recount(row, &facts.job)
            .and_then(|counting| self.inner.ops.store().count_done(row, counting).ok())
            .map(|done_from| Row {
                done_from,
                ..row.clone()
            });
        let row = counted.as_ref().unwrap_or(row);
        let verdict = hold(gate(row, &facts), row, self.courier().as_ref(), now);
        let ops = &self.inner.ops;
        let shown = match verdict {
            Gate::Wait {
                why: why @ (Why::Checking | Why::Unreadable | Why::LoginNeeded),
                ..
            } => Some(why),
            Gate::Wait {
                why: Why::Retry, ..
            } if ops.shown(&row.id) == Some(Why::Wake) => Some(Why::Wake),
            _ => None,
        };
        if shown.is_none() {
            ops.set_shown(&row.id, None);
        }
        match verdict {
            Gate::Wait { why, until_ms } => {
                if row.state != State::Waiting || row.why != why.stored() {
                    let store = ops.store();
                    let from = [State::Queued, State::Waiting];
                    if let Ok(true) =
                        store.set_state_of(row, &from, State::Waiting, Some(why), row.next_ms, now)
                    {
                        ops.set_shown(&row.id, shown);
                        self.publish(&row.id);
                    }
                } else if ops.shown(&row.id) != shown {
                    ops.set_shown(&row.id, shown);
                    self.publish(&row.id);
                }
                Some(until_ms)
            }
            Gate::NeedsUser(state) => {
                let then = match state {
                    State::Stopped => Some(OutboxThen::Stopped),
                    State::Gone => Some(OutboxThen::Gone),
                    _ => None,
                };
                if state == State::Gone {
                    self.gone_checked = Some(now);
                }
                let store = self.inner.ops.store();
                let from = [State::Queued, State::Waiting];
                if let Ok(true) = store.set_state_of(row, &from, state, None, None, now) {
                    self.publish(&row.id);
                    if let Some(then) = then {
                        self.inner.ops.emit_then(row, then);
                    }
                }
                None
            }
            Gate::Delivered => match self.sent(row) {
                true => None,
                false => Some(now + TICK_MS),
            },
            Gate::Unsure(why) => {
                let then = Some(OutboxThen::Unsure);
                match self.moved(row, row.state, State::Unsure, Some(why), None, then) {
                    true => None,
                    false => Some(now + TICK_MS),
                }
            }
            Gate::Go { guarded } => self.try_row(row, guarded, now),
        }
    }

    fn try_row(&mut self, row: &Row, guarded: bool, now: i64) -> Option<i64> {
        if let Some(rest) = self.landed_before_retry(row, now) {
            return rest;
        }
        let store = self.inner.ops.store();
        let mut taken = match store.take_unmoved(row, now) {
            Ok(Some(taken)) => taken,
            Ok(None) => return None,
            Err(_) => return Some(now + TICK_MS),
        };
        let joined = store.join_behind(&taken.id, now).unwrap_or_default();
        if !joined.is_empty() {
            if let Ok(Some(carrier)) = store.get(&taken.id) {
                taken = carrier;
            }
        }
        self.inner.ops.publish_changed(&taken);
        for row in &joined {
            self.inner
                .ops
                .publish_joined(&row.id, &row.session, &taken.id);
            self.inner.ops.emit_then(row, OutboxThen::Joined);
        }
        let courier = self.courier();
        let verifies = courier.verifies();
        let before = if verifies {
            let based = self.inner.verifier.seen(&taken);
            let _ = store.set_baseline(&taken.id, based.seen, based.anchor.as_ref());
            taken.anchor = based.anchor;
            based.seen
        } else {
            Seen::default()
        };
        let (end, tried, note) = courier.deliver(&taken, guarded);
        let ended = (self.inner.clock)();
        self.attach_until = (end == TryEnd::Ok).then_some(ended + ATTACH_IDLE_MS);
        if self.inner.stopped() && forgiven(&end, tried) {
            let undone = store.put_back(row, taken.clear_box, ended);
            if undone.is_ok() {
                self.publish(&taken.id);
                return None;
            }
        }
        let rested = match after(&end, tried, taken.tries, ended) {
            After::Verify if !verifies => self.sent(&taken),
            After::Verify => match self.inner.verifier.wait(&taken, before, ended) {
                Verdict::Sent => self.sent(&taken),
                Verdict::InQueue => {
                    let then = Some(OutboxThen::InQueue);
                    self.moved(&taken, State::Sending, State::InQueue, None, None, then);
                    false
                }
                Verdict::Pending => {
                    self.cut_short = Some(taken.id.clone());
                    true
                }
                Verdict::Unsure if ignored_command(&taken, &end, &note) => {
                    self.left_in_box(&taken, note)
                }
                Verdict::Unsure if self.left_unsent(&taken, &end, &note, ended) => false,
                Verdict::Unsure => {
                    let then = Some(OutboxThen::Unsure);
                    let why = Some(Why::NotFound);
                    self.moved(&taken, State::Sending, State::Unsure, why, None, then)
                }
            },
            After::Unsure(why) => {
                let then = Some(OutboxThen::Unsure);
                self.moved(&taken, State::Sending, State::Unsure, Some(why), None, then)
            }
            After::Box(why) => {
                self.inner.ops.set_note(&taken.id, note);
                let then = Some(OutboxThen::Box);
                self.moved(&taken, State::Sending, State::Box, Some(why), None, then)
            }
            After::Wait { why, next_ms } => {
                if why == Why::Retry && forgiven(&end, tried) {
                    let _ = self.inner.ops.store().forgive_wake(&taken.id);
                }
                match why {
                    Why::Retry => {
                        self.inner.ops.set_note(&taken.id, note);
                        let shown =
                            matches!(&end, TryEnd::Failed(Failure::Wake(_))).then_some(Why::Wake);
                        self.inner.ops.set_shown(&taken.id, shown);
                    }
                    Why::LoginNeeded => self.inner.ops.set_shown(&taken.id, Some(why)),
                    _ => {}
                }
                self.moved(
                    &taken,
                    State::Sending,
                    State::Waiting,
                    Some(why),
                    next_ms,
                    None,
                );
                false
            }
        };
        if rested {
            None
        } else {
            Some(ended + TICK_MS)
        }
    }

    fn sent(&mut self, row: &Row) -> bool {
        self.settle(Owed::Sent(row.clone()))
    }

    fn moved(
        &mut self,
        row: &Row,
        from: State,
        to: State,
        why: Option<Why>,
        next_ms: Option<i64>,
        then: Option<OutboxThen>,
    ) -> bool {
        self.settle(Owed::Moved(Move {
            row: row.clone(),
            from,
            to,
            why,
            next_ms,
            then,
        }))
    }

    fn settle(&mut self, owed: Owed) -> bool {
        for attempt in 0..LAND_TRIES {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(LAND_BACKOFF_MS * u64::from(attempt)));
            }
            if self.try_land(&owed) {
                return true;
            }
        }
        self.owed = Some(owed);
        false
    }

    fn land(&mut self, owed: Owed) -> bool {
        if self.try_land(&owed) {
            return true;
        }
        self.owed = Some(owed);
        false
    }

    fn try_land(&self, owed: &Owed) -> bool {
        match owed {
            Owed::Sent(row) => match self.inner.ops.store().sent(&row.id) {
                Ok(_) => self.announce_sent(row),
                Err(_) => false,
            },
            Owed::Found(row) => {
                match self
                    .inner
                    .ops
                    .store()
                    .delete_unsure(&row.id, row.updated_ms)
                {
                    Ok(true) => self.announce_sent(row),
                    Ok(false) => true,
                    Err(_) => false,
                }
            }
            Owed::Moved(step) => {
                let now = (self.inner.clock)();
                let store = self.inner.ops.store();
                let landed = store.set_state(
                    &step.row.id,
                    &[step.from],
                    step.to,
                    step.why,
                    step.next_ms,
                    now,
                );
                let Ok(changed) = landed else {
                    return false;
                };
                if changed {
                    self.publish(&step.row.id);
                    if let Some(then) = step.then {
                        self.inner.ops.emit_then(&step.row, then);
                    }
                }
                true
            }
        }
    }

    fn announce_sent(&self, row: &Row) -> bool {
        self.inner
            .ops
            .publish_removed(&row.id, &row.session, "sent");
        self.inner.ops.emit_then(row, OutboxThen::Sent);
        true
    }

    fn publish(&self, id: &str) {
        if let Ok(Some(row)) = self.inner.ops.store().get(id) {
            self.inner.ops.publish_changed(&row);
        }
    }
}

#[cfg(test)]
#[path = "outbox_aside_tests.rs"]
mod aside_tests;
#[cfg(test)]
#[path = "outbox_asked_tests.rs"]
mod asked_tests;
#[cfg(test)]
#[path = "outbox_join_tests.rs"]
mod join_tests;
#[path = "outbox_retry.rs"]
mod retry;
#[cfg(test)]
#[path = "outbox_review_tests.rs"]
mod review_tests;
#[cfg(test)]
#[path = "outbox_postman_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "outbox_unsure_queue_tests.rs"]
mod unsure_queue_tests;
