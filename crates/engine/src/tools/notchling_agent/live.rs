use super::host::{Live, Wired};
use super::sink::{Clock, Delivery, Event, Pick, Route, RunError, Timing, MAX_HOSTS};
use super::state::{Accept, Held, Key, Phase, Reply, St, NAME};
use crate::checks::turn_gate::{
    GateTool, TurnEnd, TurnGate, TurnVerdict, META as TURN_GATE, METHOD as GATE,
};
use crate::tools::acp::{ConfigOption, Connection, Done, Handler, Permission, Spawned, Spawner};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant};

pub(super) const REPLY_WAIT: Duration = Duration::from_secs(10);
pub(super) const WIRE_WAIT: Duration = Duration::from_secs(3);
pub(super) const ACCEPT_WAIT: Duration = Duration::from_secs(5);
pub(super) const LOAD_WAIT: Duration = Duration::from_secs(20);

pub enum Dialed {
    Attached(Spawned),
    Busy,
    Absent,
}

pub trait Dial: Send + Sync {
    fn dial(&self, id: &str) -> Dialed;
}

pub(super) type Ready = Box<dyn FnOnce(&Arc<Inner>, &Arc<Live>, Result<(), String>) + Send>;

pub(super) struct Inner {
    pub(super) spawner: Arc<dyn Spawner>,
    pub(super) dial: Option<Arc<dyn Dial>>,
    pub(super) binary: Option<String>,
    pub(super) now: Clock,
    pub(super) timing: Timing,
    pub(super) wire_wait: Duration,
    pub(super) accept_wait: Duration,
    pub(super) load_wait: Duration,
    pub(super) reply_wait: Duration,
    pub(super) live: Mutex<HashMap<Key, Arc<Live>>>,
    pub(super) seq: AtomicUsize,
    pub(super) reserved: AtomicUsize,
    pub(super) epoch: AtomicU64,
    pub(super) out: Sender<Event>,
    pub(super) gate: OnceLock<Arc<dyn TurnGate>>,
}

struct Slot(Arc<Inner>);

impl Slot {
    fn take(inner: &Arc<Inner>) -> Slot {
        inner.reserved.fetch_add(1, Ordering::SeqCst);
        Slot(inner.clone())
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.reserved.fetch_sub(1, Ordering::SeqCst);
    }
}

enum Place {
    Free(Slot),
    Taken(Arc<Live>),
}

struct Leave<'a> {
    inner: &'a Inner,
    live: &'a Arc<Live>,
}

impl Drop for Leave<'_> {
    fn drop(&mut self) {
        let mut map = self.inner.lock_live();
        let st = self.live.lock();
        if map.get(st.key()).is_some_and(|l| Arc::ptr_eq(l, self.live)) {
            map.remove(st.key());
        }
        st.left();
    }
}

struct Unborn<'a> {
    inner: &'a Inner,
    live: &'a Arc<Live>,
}

impl Drop for Unborn<'_> {
    fn drop(&mut self) {
        self.inner
            .finish_if(self.live, None, |_| self.live.unborn());
    }
}

pub(super) fn closed() -> String {
    format!("{NAME} was closed.")
}

fn late() -> String {
    format!("{NAME} didn't answer in time.")
}

impl Inner {
    pub(super) fn lock_live(&self) -> MutexGuard<'_, HashMap<Key, Arc<Live>>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self, id: &str) -> Option<Arc<Live>> {
        self.lock_live().get(&Key::Session(id.to_string())).cloned()
    }

    fn current(&self, epoch: Option<u64>) -> Result<(), RunError> {
        match epoch {
            Some(epoch) if epoch != self.epoch.load(Ordering::SeqCst) => {
                Err(RunError::Refused(closed()))
            }
            _ => Ok(()),
        }
    }

    pub(super) fn close_round(&self) -> Vec<Arc<Live>> {
        let map = self.lock_live();
        self.epoch.fetch_add(1, Ordering::SeqCst);
        map.values().cloned().collect()
    }

    pub(super) fn host(&self, id: &str) -> Option<Arc<Live>> {
        self.get(id).filter(|l| l.lock().phase() != Phase::Gone)
    }

    pub(super) fn wired(&self, live: &Arc<Live>) -> Result<Wired, RunError> {
        if let Some(wire) = live.wired(self.wire_wait) {
            return Ok(wire);
        }
        self.finish_if(live, Some(late()), |_| !live.unborn());
        Err(RunError::Refused(late()))
    }

    pub(super) fn take_back(
        &self,
        live: &Arc<Live>,
        params: Value,
        outbox: &str,
    ) -> Result<Option<Value>, RunError> {
        let (tx, rx) = channel();
        {
            let wire = self.wired(live)?;
            let mut st = live.lock();
            if st.unhold(outbox) {
                return Ok(None);
            }
            st.usable()?;
            drop(st);
            wire.request(
                "_notchling/take_back",
                params,
                Box::new(move |result| {
                    let _ = tx.send(result);
                }),
            );
        }
        match rx.recv_timeout(self.reply_wait) {
            Ok(result) => result.map(Some).map_err(RunError::Refused),
            Err(_) => Err(RunError::Refused(late())),
        }
    }

    fn ask(&self, live: &Arc<Live>, method: &str, params: Value, done: Done) -> bool {
        let Ok(wire) = self.wired(live) else {
            return false;
        };
        if live.lock().usable().is_err() {
            return false;
        }
        wire.request(method, params, done);
        true
    }

    fn reserve(self: &Arc<Self>, key: &Key, epoch: Option<u64>) -> Result<Place, RunError> {
        let (slot, victim) = {
            let map = self.lock_live();
            self.current(epoch)?;
            if let Some(existing) = map.get(key) {
                return Ok(Place::Taken(existing.clone()));
            }
            let mut open: Vec<(f64, &Arc<Live>)> = map
                .values()
                .filter_map(|l| {
                    let st = l.lock();
                    st.phase().open().then(|| (st.last_used(), l))
                })
                .collect();
            let victim = if open.len() + self.reserved.load(Ordering::SeqCst) < MAX_HOSTS {
                None
            } else {
                open.sort_by(|a, b| a.0.total_cmp(&b.0));
                let oldest = open.into_iter().find(|(_, l)| l.lock().close_idle());
                let (_, found) = oldest.ok_or(RunError::Full(MAX_HOSTS))?;
                Some(found.clone())
            };
            (Slot::take(self), victim)
        };
        if let Some(victim) = victim {
            if let Ok(wire) = self.wired(&victim) {
                self.shutdown(&victim, wire, Vec::new());
            }
        }
        Ok(Place::Free(slot))
    }

    fn drop_unstarted(&self, live: &Arc<Live>) -> bool {
        self.finish_if(live, Some(closed()), |st| {
            live.unborn() || st.phase() == Phase::Starting
        })
    }

    pub(super) fn begin_close(self: &Arc<Self>, live: &Arc<Live>) {
        if self.drop_unstarted(live) {
            return;
        }
        let Ok(wire) = self.wired(live) else {
            return;
        };
        let replies = live.lock().close();
        if let Some(replies) = replies {
            self.shutdown(live, wire, replies);
        }
    }

    pub(super) fn begin_close_unless_working(self: &Arc<Self>, live: &Arc<Live>) -> bool {
        if live.lock().phase().turn() {
            return false;
        }
        if self.drop_unstarted(live) {
            return true;
        }
        let Some(wire) = live.wired(self.wire_wait) else {
            let mut working = false;
            self.finish_if(live, Some(late()), |st| {
                working = st.phase().turn();
                !working
            });
            return !working;
        };
        let replies = {
            let mut st = live.lock();
            if st.phase().turn() {
                return false;
            }
            st.close()
        };
        if let Some(replies) = replies {
            self.shutdown(live, wire, replies);
        }
        true
    }

    pub(super) fn shutdown(self: &Arc<Self>, live: &Arc<Live>, wire: Wired, replies: Vec<Reply>) {
        let told = catch_unwind(AssertUnwindSafe(move || {
            wire.reply(replies);
            wire.close_input();
        }));
        let (runner, l) = (self.clone(), live.clone());
        let wait = self.timing.kill_wait();
        let started = Instant::now();
        std::thread::spawn(move || {
            while !l.is_closed() && started.elapsed() < wait {
                std::thread::sleep(Duration::from_millis(10));
            }
            runner.finish(&l, None);
        });
        if let Err(panic) = told {
            resume_unwind(panic);
        }
    }

    pub(super) fn finish(&self, live: &Arc<Live>, why: Option<String>) -> bool {
        self.finish_if(live, why, |_| true)
    }

    pub(super) fn finish_if(
        &self,
        live: &Arc<Live>,
        why: Option<String>,
        only: impl FnOnce(&St) -> bool,
    ) -> bool {
        {
            let mut st = live.lock();
            if !only(&st) || !st.gone(why) {
                return false;
            }
        }
        let _leave = Leave { inner: self, live };
        live.kill();
        true
    }

    fn bear(
        &self,
        live: &Arc<Live>,
        binary: &str,
        folder: &str,
        attach: Option<&str>,
        first: &mut Option<Held>,
    ) -> Result<(), RunError> {
        let _unborn = Unborn { inner: self, live };
        let dialed = match (attach, self.dial.as_ref()) {
            (Some(id), Some(dial)) => dial.dial(id),
            _ => Dialed::Absent,
        };
        match dialed {
            Dialed::Attached(spawned) => {
                return if live.attach(Connection::new(spawned, NAME), first) {
                    Ok(())
                } else {
                    Err(RunError::Start(closed()))
                };
            }
            Dialed::Busy => {
                let id = attach.unwrap_or_default();
                let taken = format!("The session {id} is open somewhere else.");
                return Err(RunError::Start(taken));
            }
            Dialed::Absent => {}
        }
        let wanted = || live.lock().phase() != Phase::Gone;
        let args = ["agent".to_string(), "acp".to_string()];
        let spawned = self
            .spawner
            .spawn_while(binary, &args, folder, &wanted)
            .map_err(|e| {
                if wanted() {
                    RunError::Start(format!("Couldn't start {NAME}: {e}"))
                } else {
                    RunError::Start(closed())
                }
            })?;
        if live.attach(Connection::new(spawned, NAME), first) {
            Ok(())
        } else {
            Err(RunError::Start(closed()))
        }
    }

    pub(super) fn launch(
        self: &Arc<Self>,
        folder: &str,
        key: Key,
        ready: Ready,
        first: &mut Option<Held>,
        epoch: Option<u64>,
    ) -> Result<(Arc<Live>, bool), RunError> {
        let binary = self.binary.clone().ok_or(RunError::NoBinary)?;
        let slot = match self.reserve(&key, epoch)? {
            Place::Free(slot) => slot,
            Place::Taken(existing) => return Ok((existing, false)),
        };
        let attach = match &key {
            Key::Session(id) => Some(id.clone()),
            _ => None,
        };
        let st = St::new(key.clone(), (self.now)(), self.out.clone());
        let (live, wire) = Live::seat(st);
        {
            let mut map = self.lock_live();
            self.current(epoch)?;
            if let Some(existing) = map.get(&key).cloned() {
                return Ok((existing, false));
            }
            map.insert(key, live.clone());
            drop(slot);
        }
        self.bear(&live, &binary, folder, attach.as_deref(), first)?;
        live.listen(Arc::new(Wire {
            live: Arc::downgrade(&live),
            runner: Arc::downgrade(self),
        }));
        let params = json!({
            "protocolVersion": 1,
            "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
            "clientInfo": {"name": "Notchling", "version": "1"},
        });
        let (runner, l) = (self.clone(), live.clone());
        wire.request(
            "initialize",
            params,
            Box::new(move |r| {
                if let Ok(reply) = &r {
                    l.lock().announced(reply);
                }
                ready(&runner, &l, r.map(|_| ()))
            }),
        );
        Ok((live, true))
    }

    pub(super) fn open(
        self: &Arc<Self>,
        id: &str,
        folder: &str,
        first: &mut Option<Held>,
        epoch: Option<u64>,
    ) -> Result<Arc<Live>, RunError> {
        let now = (self.now)();
        let found = {
            let map = self.lock_live();
            self.current(epoch)?;
            map.get(&Key::Session(id.to_string())).cloned()
        };
        if let Some(live) = found {
            live.lock().touch(now)?;
            return Ok(live);
        }
        let mut params = json!({"sessionId": id, "cwd": folder, "mcpServers": []});
        if self.gate.get().is_some() {
            params["_meta"][TURN_GATE] = json!(true);
        }
        let ready: Ready = Box::new(move |runner, live, ready| {
            if let Err(e) = ready {
                runner.finish(live, Some(e));
                return;
            }
            let (runner2, l2) = (runner.clone(), live.clone());
            let done: Done = Box::new(move |result| match result {
                Ok(r) => runner2.loaded(&l2, &r),
                Err(e) => {
                    runner2.finish(&l2, Some(e));
                }
            });
            runner.ask(live, "session/load", params, done);
        });
        let key = Key::Session(id.to_string());
        let (live, created) = self.launch(folder, key, ready, first, epoch)?;
        if !created {
            live.lock().touch(now)?;
        }
        Ok(live)
    }

    pub(super) fn start(
        self: &Arc<Self>,
        folder: &str,
        pick: &Pick,
        epoch: Option<u64>,
    ) -> Result<String, RunError> {
        let key = Key::Starting(self.seq.fetch_add(1, Ordering::SeqCst));
        let (tx, rx) = channel();
        let mut meta = pick.to_meta();
        if self.gate.get().is_some() {
            meta[TURN_GATE] = json!(true);
        }
        let params = json!({"cwd": folder, "mcpServers": [], "_meta": meta});
        let ready: Ready = Box::new(move |runner, live, ready| {
            if let Err(e) = ready {
                let _ = tx.send(Err(RunError::Start(e)));
                return;
            }
            let (runner2, l2, told) = (runner.clone(), live.clone(), tx.clone());
            let done: Done = Box::new(move |result| {
                let made = result.map_err(RunError::Start);
                let _ = told.send(made.and_then(|r| runner2.adopt(&l2, &r)));
            });
            if !runner.ask(live, "session/new", params, done) {
                let _ = tx.send(Err(RunError::Start(closed())));
            }
        });
        let (live, _) = self.launch(folder, key, ready, &mut None, epoch)?;
        let late = |_| Err(RunError::Start(format!("{NAME} didn't start in time.")));
        let made = rx.recv_timeout(self.timing.load_wait());
        self.conclude(&live, made.unwrap_or_else(late))
    }

    pub(super) fn conclude(
        &self,
        live: &Arc<Live>,
        made: Result<String, RunError>,
    ) -> Result<String, RunError> {
        let error = match made {
            Ok(id) => return Ok(id),
            Err(error) => error,
        };
        if self.finish_if(live, Some(error.to_string()), |st| st.session().is_none()) {
            return Err(error);
        }
        let adopted = live.lock().session().map(String::from);
        adopted.ok_or(error)
    }

    pub(super) fn adopt(&self, live: &Arc<Live>, result: &Value) -> Result<String, RunError> {
        let id = result
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| RunError::Start(format!("{NAME} didn't start a session.")))?;
        let now = (self.now)();
        let key = Key::Session(id.to_string());
        let mut map = self.lock_live();
        let mut st = live.lock();
        let old = st.key().clone();
        if map.contains_key(&key) || !st.adopt(id, now, result) {
            return Err(RunError::Start(closed()));
        }
        map.remove(&old);
        map.insert(key, live.clone());
        Ok(id.to_string())
    }

    fn loaded(self: &Arc<Self>, live: &Arc<Live>, result: &Value) {
        let now = (self.now)();
        let Ok(wire) = self.wired(live) else {
            return;
        };
        let (session, held) = {
            let mut st = live.lock();
            let held = st.loaded(now, result);
            (st.session().unwrap_or_default().to_string(), held)
        };
        for (route, h) in held {
            self.send(&wire, live, &session, route, &h.text, &h.outbox);
        }
    }

    pub(super) fn until_loaded(&self, live: &Arc<Live>) -> Result<(), RunError> {
        let waiting = live.lock().when_loaded()?;
        let Some(loaded) = waiting else {
            return Ok(());
        };
        let wait = self.load_wait.min(self.timing.load_wait());
        let told = loaded.recv_timeout(wait);
        told.unwrap_or_else(|_| Err(RunError::Refused(late())))
    }

    pub(super) fn prompt(
        self: &Arc<Self>,
        live: &Arc<Live>,
        text: &str,
        outbox: &str,
        delivery: Delivery,
    ) -> Result<Route, RunError> {
        let now = (self.now)();
        let wire = self.wired(live)?;
        let (tx, rx) = channel();
        let (route, session) = {
            let mut st = live.lock();
            let route = st.prompt(now, text, outbox, delivery)?;
            if route == Route::Prompt {
                st.expect_accept(outbox, tx.clone());
            }
            (route, st.session().unwrap_or_default().to_string())
        };
        let Some((method, params)) = request_of(route, &session, text, outbox) else {
            return Ok(route);
        };
        wire.request(method, params, self.done(live, route, outbox, Some(tx)));
        drop(wire);
        let wait = if route == Route::Prompt {
            self.accept_wait
        } else {
            self.reply_wait
        };
        match rx.recv_timeout(wait) {
            Ok(Ok(())) => Ok(route),
            Ok(Err(e)) => Err(RunError::Refused(e)),
            Err(RecvTimeoutError::Timeout) => Err(RunError::Refused(late())),
            Err(RecvTimeoutError::Disconnected) => Err(RunError::Refused(closed())),
        }
    }

    fn done(
        self: &Arc<Self>,
        live: &Arc<Live>,
        route: Route,
        outbox: &str,
        tell: Option<Accept>,
    ) -> Done {
        let (runner, l, outbox) = (self.clone(), live.clone(), outbox.to_string());
        Box::new(move |result| {
            let now = (runner.now)();
            if route == Route::Prompt {
                l.lock().turn_ended(now, result);
                return;
            }
            l.lock().posted(now, &outbox);
            if let Some(tell) = tell {
                let _ = tell.send(result.map(|_| ()));
            }
        })
    }

    fn send(
        self: &Arc<Self>,
        wire: &Wired,
        live: &Arc<Live>,
        session: &str,
        route: Route,
        text: &str,
        outbox: &str,
    ) {
        let Some((method, params)) = request_of(route, session, text, outbox) else {
            return;
        };
        wire.request(method, params, self.done(live, route, outbox, None));
    }
}

fn request_of(
    route: Route,
    session: &str,
    text: &str,
    outbox: &str,
) -> Option<(&'static str, Value)> {
    match route {
        Route::Loading => None,
        Route::Prompt => Some((
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "text", "text": text}], "_meta": {"outbox": outbox}}),
        )),
        Route::Steer => Some((
            "_notchling/steer",
            json!({"sessionId": session, "text": text, "outbox": outbox}),
        )),
        Route::Queue => Some((
            "_notchling/queue",
            json!({"sessionId": session, "text": text, "outbox": outbox}),
        )),
    }
}

fn compaction(params: &Value) -> bool {
    params.get("kind").and_then(Value::as_str) == Some("compact")
}

enum Asked {
    Permission(Box<Permission>),
    Question {
        call: String,
        question: String,
        options: Vec<String>,
    },
}

fn asked(id: &Value, method: &str, params: &Value) -> Option<Asked> {
    match method {
        "session/request_permission" => {
            Permission::parse(id, params).map(|p| Asked::Permission(Box::new(p)))
        }
        "_notchling/ask" => {
            let text = |key| params.get(key).and_then(Value::as_str).unwrap_or_default();
            let question = text("question").to_string();
            let options = params
                .get("options")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .filter_map(|o| o.as_str().map(String::from))
                .collect();
            Some(Asked::Question {
                call: text("toolCallId").to_string(),
                question,
                options,
            })
        }
        _ => None,
    }
}

fn verdict_of(
    gate: Option<Arc<dyn TurnGate>>,
    end: Option<TurnEnd>,
    session: Option<String>,
) -> Value {
    let verdict = match (gate, end, session) {
        (Some(gate), Some(end), Some(session)) => gate.ended(&TurnEnd {
            provider: GateTool::Notchling,
            session,
            ..end
        }),
        _ => TurnVerdict::Pass,
    };
    serde_json::to_value(&verdict).unwrap_or_else(|_| json!({"verdict": "pass"}))
}

fn gated(live: Arc<Live>, runner: Arc<Inner>, id: Value, params: &Value) {
    let session = match live.lock().key() {
        Key::Session(session) => Some(session.clone()),
        Key::Starting(_) => None,
    };
    let end = serde_json::from_value::<TurnEnd>(params.clone()).ok();
    let gate = runner.gate.get().cloned();
    let (here, there, rpc) = (live.clone(), runner.clone(), id.clone());
    let spawned = std::thread::Builder::new()
        .name("agent-turn-gate".to_string())
        .spawn(move || {
            let answer = catch_unwind(AssertUnwindSafe(|| verdict_of(gate, end, session)))
                .unwrap_or_else(|_| json!({"verdict": "pass"}));
            if let Ok(wire) = there.wired(&here) {
                wire.reply(vec![(rpc, answer)]);
            }
        });
    if spawned.is_err() {
        if let Ok(wire) = runner.wired(&live) {
            wire.reply(vec![(id, json!({"verdict": "pass"}))]);
        }
    }
}

pub(super) struct Wire {
    live: Weak<Live>,
    runner: Weak<Inner>,
}

impl Wire {
    fn both(&self) -> Option<(Arc<Live>, Arc<Inner>)> {
        Some((self.live.upgrade()?, self.runner.upgrade()?))
    }
}

impl Handler for Wire {
    fn notification(&self, method: &str, params: &Value) {
        let Some((live, runner)) = self.both() else {
            return;
        };
        let now = (runner.now)();
        match method {
            "session/update" => {
                let Some(update) = params.get("update").filter(|u| u.is_object()) else {
                    return;
                };
                match update.get("sessionUpdate").and_then(Value::as_str) {
                    Some("config_option_update") => {
                        let fresh = ConfigOption::parse(update.get("configOptions"));
                        live.lock().config_changed(fresh);
                    }
                    _ => live.lock().chunk(now),
                }
            }
            "_notchling/accepted" => {
                if let Some(outbox) = params.get("outbox").and_then(Value::as_str) {
                    live.lock().accepted(outbox);
                }
            }
            "_notchling/prompt_withdrawn" => {
                let text = |key| params.get(key).and_then(Value::as_str).unwrap_or_default();
                live.lock()
                    .withdrawn(text("kind"), text("toolCallId"), text("reason"));
            }
            "_notchling/turn_start" => live.lock().queued_started(now, compaction(params)),
            "_notchling/turn_end" => {
                let result = match params.get("error").and_then(Value::as_str) {
                    Some(error) => Err(error.to_string()),
                    None => Ok(params.clone()),
                };
                let compacted = params.get("compacted").and_then(Value::as_bool);
                live.lock()
                    .queued_ended(now, result, compaction(params), compacted);
            }
            _ => {}
        }
    }

    fn request(&self, id: &Value, method: &str, params: &Value) {
        let Some((live, runner)) = self.both() else {
            return;
        };
        if method == GATE {
            gated(live, runner, id.clone(), params);
            return;
        }
        let now = (runner.now)();
        let asked = asked(id, method, params);
        let Ok(wire) = runner.wired(&live) else {
            return;
        };
        let replies = {
            let mut st = live.lock();
            match asked {
                _ if st.usable().is_err() => return,
                Some(Asked::Permission(permission)) => st.permission_asked(*permission, now),
                Some(Asked::Question {
                    call,
                    question,
                    options,
                }) => st.asked(id, call, question, options, now),
                None => {
                    drop(st);
                    wire.refuse(id);
                    return;
                }
            }
        };
        wire.reply(replies);
    }

    fn exit(&self, message: Option<String>) {
        if let Some((live, runner)) = self.both() {
            runner.finish(&live, message);
        }
    }
}
