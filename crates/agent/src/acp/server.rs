use super::out::Out;
use super::prompter::{AcpPrompter, Gone, WAIT, WAIT_MAX};
use super::session::{self, Prepared};
use super::wire;
use crate::cli::{Args, Deps, OK};
use crate::model_options::Effort;
use crate::permission::{Mode, Permissions, Prompter};
use crate::run::{Event, Mailbox, Outcome, Session};
use crate::secrets::{Env, Masker};
use crate::transcript::{Line, Record};
use notchling_engine::tools::acp::{Connection, Handler, Source, METHOD_NOT_FOUND};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

const INVALID_PARAMS: i64 = -32602;
const FAILED: i64 = -32603;
const LOST: &str = "host_gone";
const NO_SESSION: &str = "No session is open: send session/new first.";
const CLOSING: &str = "The session is closing.";

pub(super) enum Msg {
    Request {
        id: Value,
        method: String,
        params: Value,
        cancel: Option<Arc<AtomicBool>>,
        out: Out,
    },
    Wake,
    Exit,
}

pub(super) struct Live {
    pub(super) id: String,
    pub(super) mailbox: Mailbox,
    pub(super) model: String,
    pub(super) mode: Mode,
    pub(super) effort: Option<Effort>,
    pub(super) seen: HashMap<String, String>,
}

#[derive(Clone, Default)]
enum Phase {
    #[default]
    Idle,
    Claimed(Arc<AtomicBool>),
    Queued(Arc<AtomicBool>),
    Running(Arc<AtomicBool>),
}

#[derive(Default)]
struct Gate {
    phase: Phase,
    closed: bool,
    setup: Option<Arc<AtomicBool>>,
    audience: Option<Out>,
    owed: Option<Out>,
    asker: Option<Out>,
    putting: usize,
}

#[derive(Default)]
pub(super) struct State {
    live: Mutex<Option<Live>>,
    gate: Mutex<Gate>,
    pub(super) signal: Arc<AtomicBool>,
    turn: Option<Arc<AtomicBool>>,
    ctrl: Option<Arc<AtomicBool>>,
    id: OnceLock<String>,
}

impl State {
    #[cfg(unix)]
    pub(super) fn bound(ctrl: Arc<AtomicBool>, turn: Arc<AtomicBool>) -> State {
        State {
            turn: Some(turn),
            ctrl: Some(ctrl),
            ..State::default()
        }
    }

    pub(super) fn named(&self, id: &str) {
        let _ = self.id.set(id.to_string());
    }

    pub(super) fn heard_by(&self, out: &Out) {
        self.gate().audience = Some(out.clone());
    }

    fn fresh(&self) -> Arc<AtomicBool> {
        match &self.turn {
            Some(turn) => {
                turn.store(false, Ordering::SeqCst);
                turn.clone()
            }
            None => Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn live(&self) -> MutexGuard<'_, Option<Live>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn gate(&self) -> MutexGuard<'_, Gate> {
        self.gate.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn free(&self, gate: &Gate) -> bool {
        !gate.closed && !self.signal.load(Ordering::SeqCst) && matches!(gate.phase, Phase::Idle)
    }

    fn start(&self, out: &Out) {
        let session = self.id.get().map_or("", String::as_str);
        out.notify("_notchling/turn_start", json!({"sessionId": session}));
    }

    fn announce(&self, gate: &mut Gate) {
        let asker = gate.asker.as_ref();
        let told = gate
            .audience
            .clone()
            .filter(|audience| !asker.is_some_and(|asker| asker.same(audience)));
        if let Some(out) = &told {
            self.start(out);
        }
        gate.owed = told;
    }

    fn open(&self, asker: Option<&Out>, running: bool) -> Option<Arc<AtomicBool>> {
        let mut gate = self.gate();
        if !self.free(&gate) {
            return None;
        }
        let flag = self.fresh();
        gate.phase = match running {
            true => Phase::Running(flag.clone()),
            false => Phase::Claimed(flag.clone()),
        };
        gate.asker = asker.cloned();
        self.announce(&mut gate);
        Some(flag)
    }

    #[cfg(test)]
    pub(super) fn claim(&self) -> Option<Arc<AtomicBool>> {
        self.open(None, false)
    }

    pub(super) fn claim_for(&self, asker: &Out) -> Option<Arc<AtomicBool>> {
        self.open(Some(asker), false)
    }

    #[cfg(unix)]
    pub(super) fn take(&self) -> Option<Arc<AtomicBool>> {
        self.open(None, true)
    }

    fn next(&self, gate: &mut Gate, pending: bool) -> bool {
        let starts = pending && self.free(gate);
        if starts {
            gate.phase = Phase::Queued(self.fresh());
            gate.asker = None;
            self.announce(gate);
        }
        starts
    }

    pub(super) fn queue<T>(
        &self,
        put: impl FnOnce() -> T,
        undo: impl FnOnce(&T),
        told: impl FnOnce(&T, bool),
    ) -> Option<T> {
        {
            let mut gate = self.gate();
            if gate.closed || self.signal.load(Ordering::SeqCst) {
                return None;
            }
            gate.putting += 1;
        }
        let queued = put();
        let mut gate = self.gate();
        gate.putting -= 1;
        if gate.closed || self.signal.load(Ordering::SeqCst) {
            drop(gate);
            undo(&queued);
            return None;
        }
        let starts = self.next(&mut gate, true);
        told(&queued, starts);
        Some(queued)
    }

    pub(super) fn begin_queued(&self) -> Option<Arc<AtomicBool>> {
        let mut gate = self.gate();
        let Phase::Queued(flag) = gate.phase.clone() else {
            return None;
        };
        gate.phase = Phase::Running(flag.clone());
        Some(flag)
    }

    pub(super) fn finish(
        &self,
        pending: impl FnOnce() -> bool,
        ended: Value,
        answer: impl FnOnce(),
    ) -> bool {
        let mut gate = self.gate();
        gate.phase = Phase::Idle;
        gate.asker = None;
        for flag in [&self.turn, &self.ctrl].into_iter().flatten() {
            flag.store(false, Ordering::SeqCst);
        }
        let owed = gate.owed.take();
        let more = gate.putting == 0 && pending();
        let starts = self.next(&mut gate, more);
        answer();
        if let Some(out) = owed {
            out.notify("_notchling/turn_end", ended);
        }
        starts
    }

    pub(super) fn watch(&self, out: &Out, loaded: impl FnOnce()) {
        let mut gate = self.gate();
        loaded();
        gate.audience = Some(out.clone());
        let knows = [&gate.owed, &gate.asker]
            .into_iter()
            .flatten()
            .any(|known| known.same(out));
        if !matches!(gate.phase, Phase::Idle) && !knows {
            self.start(out);
            gate.owed = Some(out.clone());
        }
    }

    #[cfg(unix)]
    pub(super) fn leave(&self, out: &Out) {
        let mut gate = self.gate();
        let gate = &mut *gate;
        for held in [&mut gate.audience, &mut gate.owed] {
            if held.as_ref().is_some_and(|known| known.same(out)) {
                *held = None;
            }
        }
    }

    pub(super) fn listener(&self) -> Option<Out> {
        let gate = self.gate();
        gate.audience.clone().or_else(|| gate.asker.clone())
    }

    #[cfg(unix)]
    pub(super) fn relay(&self) {
        if !self.ctrl.as_ref().is_some_and(|c| c.load(Ordering::SeqCst)) {
            return;
        }
        if let Phase::Running(flag) = &self.gate().phase {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub(super) fn begin(&self) {
        let mut gate = self.gate();
        if let Phase::Claimed(flag) = gate.phase.clone() {
            gate.phase = Phase::Running(flag);
        }
    }

    pub(super) fn cancel(&self) {
        let gate = self.gate();
        Self::trip(&gate);
    }

    pub(super) fn close(&self) {
        let mut gate = self.gate();
        gate.closed = true;
        Self::trip(&gate);
    }

    pub(super) fn begin_setup(&self) {
        self.gate().setup = Some(Arc::new(AtomicBool::new(false)));
    }

    pub(super) fn end_setup(&self) {
        self.gate().setup = None;
    }

    pub(super) fn is_closed(&self) -> bool {
        self.signal.load(Ordering::SeqCst) || self.gate().closed
    }

    pub(super) fn interrupted(&self) -> bool {
        let gate = self.gate();
        gate.closed
            || self.signal.load(Ordering::SeqCst)
            || gate
                .setup
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::SeqCst))
            || matches!(&gate.phase, Phase::Claimed(flag) | Phase::Running(flag) if flag.load(Ordering::SeqCst))
    }

    fn trip(gate: &Gate) {
        if let Some(flag) = &gate.setup {
            flag.store(true, Ordering::SeqCst);
        }
        if let Phase::Claimed(flag) | Phase::Queued(flag) | Phase::Running(flag) = &gate.phase {
            flag.store(true, Ordering::SeqCst);
        }
    }
}

fn field_outbox(params: &Value) -> Option<&str> {
    params
        .get("outbox")
        .and_then(Value::as_str)
        .filter(|o| !o.is_empty())
}

fn duplicate(known: &str) -> Value {
    if known.is_empty() {
        json!({"duplicate": true})
    } else {
        json!({"duplicate": true, "id": known})
    }
}

pub(super) struct Front {
    pub(super) out: Out,
    pub(super) tx: Mutex<Sender<Msg>>,
    pub(super) state: Arc<State>,
    pub(super) signal: Arc<AtomicBool>,
    pub(super) detach: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Front {
    fn send(&self, msg: Msg) {
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(msg);
    }

    fn refuse(&self, id: &Value, message: &str) {
        self.out.respond_error(id, INVALID_PARAMS, message);
    }

    fn matching<'a>(
        &self,
        id: &Value,
        params: &Value,
        live: &'a mut Option<Live>,
    ) -> Option<&'a mut Live> {
        let Some(open) = live.as_mut() else {
            self.refuse(id, NO_SESSION);
            return None;
        };
        if self.state.is_closed() {
            self.refuse(id, CLOSING);
            return None;
        }
        match params.get("sessionId").and_then(Value::as_str) {
            Some(named) if named != open.id => {
                self.refuse(id, "That is not this session.");
                None
            }
            _ => Some(open),
        }
    }

    fn set_option(&self, id: &Value, params: &Value) {
        let mut guard = self.state.live();
        let Some(live) = self.matching(id, params, &mut guard) else {
            return;
        };
        let option = params.get("configId").and_then(Value::as_str);
        let value = params.get("value").and_then(Value::as_str);
        let (Some(option), Some(value)) = (option, value) else {
            self.refuse(id, "set_config_option needs configId and value.");
            return;
        };
        let done = match option {
            "model" => live.mailbox.set_model(value).map(|()| {
                live.model = value.to_string();
            }),
            "mode" => Mode::parse(value)
                .and_then(|mode| {
                    live.mailbox.set_mode(mode, false)?;
                    Ok(mode)
                })
                .map(|mode| live.mode = mode),
            "effort" if value == "default" && live.effort.is_none() => Ok(()),
            "effort" => Effort::parse(value).map_err(str::to_string).map(|effort| {
                live.mailbox.set_effort(effort);
                live.effort = Some(effort);
            }),
            other => Err(format!("{other} is not an option.")),
        };
        match done {
            Ok(()) => {
                let options = wire::options(
                    &live.model,
                    live.mode,
                    live.effort,
                    &live.mailbox.models().unwrap_or_default(),
                );
                drop(guard);
                self.out.respond(id, json!({"configOptions": options}));
            }
            Err(message) => {
                drop(guard);
                self.refuse(id, &message);
            }
        }
    }

    fn put(&self, id: &Value, params: &Value, steer: bool) {
        let mut guard = self.state.live();
        let Some(live) = self.matching(id, params, &mut guard) else {
            return;
        };
        let Some(text) = params
            .get("text")
            .and_then(Value::as_str)
            .filter(|t| !t.trim().is_empty())
        else {
            drop(guard);
            self.refuse(id, "A message needs text.");
            return;
        };
        let outbox = field_outbox(params);
        if let Some(known) = outbox.and_then(|o| live.seen.get(o)).cloned() {
            drop(guard);
            self.out.respond(id, duplicate(&known));
            return;
        }
        let source = params
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("acp");
        let mailbox = live.mailbox.clone();
        drop(guard);
        let queued = self.state.queue(
            || match steer {
                true => mailbox.steer(text, source, outbox),
                false => mailbox.queue(text, source, outbox),
            },
            |queued| {
                mailbox.take_back(queued);
            },
            |queued, _| {
                self.out
                    .respond(id, json!({"id": queued, "duplicate": false}));
            },
        );
        let Some(queued) = queued else {
            self.refuse(id, CLOSING);
            return;
        };
        if let (Some(outbox), Some(live)) = (outbox, self.state.live().as_mut()) {
            live.seen.insert(outbox.to_string(), queued);
        }
        self.send(Msg::Wake);
    }

    fn take_back(&self, id: &Value, params: &Value) {
        let mut guard = self.state.live();
        let Some(live) = self.matching(id, params, &mut guard) else {
            return;
        };
        let by_id = params.get("id").and_then(Value::as_str);
        let by_outbox = field_outbox(params);
        let named = match (by_id, by_outbox) {
            (Some(named), _) => Some(named.to_string()),
            (None, Some(outbox)) => live.seen.get(outbox).cloned().filter(|k| !k.is_empty()),
            (None, None) => {
                drop(guard);
                self.refuse(id, "take_back needs id or outbox.");
                return;
            }
        };
        let Some(named) = named else {
            drop(guard);
            self.out.respond(id, json!({"taken": false}));
            return;
        };
        let taken = live.mailbox.take_back(&named);
        if taken {
            live.seen.retain(|_, queued| *queued != named);
        }
        drop(guard);
        self.out.respond(id, json!({"taken": taken}));
    }

    fn load(&self, id: &Value, params: &Value) {
        let mut guard = self.state.live();
        let Some(live) = self.matching(id, params, &mut guard) else {
            return;
        };
        let options = wire::options(
            &live.model,
            live.mode,
            live.effort,
            &live.mailbox.models().unwrap_or_default(),
        );
        drop(guard);
        self.state.watch(&self.out, || {
            self.out.respond(id, json!({"configOptions": options}))
        });
    }

    fn prompt(&self, id: &Value, params: &Value) {
        let mut guard = self.state.live();
        let Some(live) = self.matching(id, params, &mut guard) else {
            return;
        };
        let outbox = wire::outbox_of(params);
        if let Some(known) = outbox.and_then(|o| live.seen.get(o)).cloned() {
            drop(guard);
            self.out.respond(
                id,
                json!({"stopReason": "end_turn", "_meta": duplicate(&known)}),
            );
            return;
        }
        let Some(flag) = self.state.claim_for(&self.out) else {
            drop(guard);
            self.refuse(
                id,
                "A turn is running: queue or steer the message with _notchling/queue.",
            );
            return;
        };
        if let Some(outbox) = outbox {
            live.seen.insert(outbox.to_string(), String::new());
        }
        let session = live.id.clone();
        drop(guard);
        if let Some(outbox) = outbox {
            self.out.notify(
                "_notchling/accepted",
                json!({"sessionId": session, "outbox": outbox}),
            );
        }
        self.send(Msg::Request {
            id: id.clone(),
            method: "session/prompt".into(),
            params: params.clone(),
            cancel: Some(flag),
            out: self.out.clone(),
        });
    }
}

impl Handler for Front {
    fn notification(&self, method: &str, _params: &Value) {
        if method == "session/cancel" {
            self.state.cancel();
        }
    }

    fn request(&self, id: &Value, method: &str, params: &Value) {
        let attached = self.detach.is_some();
        match method {
            "initialize" if attached => self.out.respond(id, wire::initialize()),
            "session/load" if attached => self.load(id, params),
            "session/new" if attached => {
                self.refuse(id, "One session runs in this process: it is already open.")
            }
            "initialize" | "session/new" | "session/load" => self.send(Msg::Request {
                id: id.clone(),
                method: method.to_string(),
                params: params.clone(),
                cancel: None,
                out: self.out.clone(),
            }),
            "session/prompt" => self.prompt(id, params),
            "session/set_config_option" => self.set_option(id, params),
            "_notchling/queue" => self.put(id, params, false),
            "_notchling/steer" => self.put(id, params, true),
            "_notchling/take_back" => self.take_back(id, params),
            _ => self
                .out
                .respond_error(id, METHOD_NOT_FOUND, "Not supported"),
        }
    }

    fn exit(&self, _message: Option<String>) {
        if let Some(detach) = &self.detach {
            detach();
            return;
        }
        self.state.close();
        self.signal.store(true, Ordering::SeqCst);
        self.send(Msg::Exit);
    }
}

pub fn serve<R, W>(
    deps: &mut Deps,
    args: &Args,
    location: Option<(&Path, &Path)>,
    reader: R,
    writer: W,
) -> i32
where
    R: Source,
    W: Write + Send + 'static,
{
    let home = crate::cli::resolve_home(args, deps.env.as_ref(), &deps.default_home);
    let conn = Connection::over(reader, writer, "The ACP client");
    let out = Out::over(&conn);
    let (tx, rx) = channel();
    let signal = deps.cancel.clone();
    let state = Arc::new(State {
        signal: signal.clone(),
        ..State::default()
    });
    state.heard_by(&out);
    let stop = Arc::new(AtomicBool::new(false));
    let teardown = Teardown {
        state: state.clone(),
        stop: stop.clone(),
        watcher: Some(watch(&signal, &stop, &state, tx.clone())),
        conn: conn.clone(),
        out: out.clone(),
    };
    conn.start(Arc::new(Front {
        out: out.clone(),
        tx: Mutex::new(tx),
        state: state.clone(),
        signal,
        detach: None,
    }));
    let wait = prompt_wait(deps.env.as_ref());
    let gone: Gone = {
        let state = state.clone();
        Arc::new(move || state.interrupted())
    };
    let asker = |id: &str, masker: &Masker| -> Arc<dyn Prompter> {
        Arc::new(AcpPrompter::new(
            conn.clone(),
            out.clone(),
            id,
            masker,
            gone.clone(),
            wait,
        ))
    };
    let mut code = OK;
    while let Ok(msg) = rx.recv() {
        let Msg::Request {
            id, method, params, ..
        } = msg
        else {
            if matches!(msg, Msg::Exit) {
                break;
            }
            continue;
        };
        match method.as_str() {
            "initialize" => out.respond(&id, wire::initialize()),
            "session/new" | "session/load" => {
                let start = match wire::start_of(&method, &params) {
                    Ok(start) => start,
                    Err(message) => {
                        out.respond_error(&id, INVALID_PARAMS, &message);
                        continue;
                    }
                };
                state.begin_setup();
                let prepared = session::prepare(deps, args, &home, location, &start, &asker);
                state.end_setup();
                match prepared {
                    Ok(_) if state.is_closed() => break,
                    Ok(prepared) => {
                        let hosted = catch_unwind(AssertUnwindSafe(|| {
                            host(prepared, &out, &state, &rx, &id, &method)
                        }));
                        if hosted.is_err() {
                            code = 1;
                        }
                        break;
                    }
                    Err(_) if state.is_closed() => break,
                    Err(message) => out.respond_error(&id, FAILED, &message),
                }
            }
            _ => out.respond_error(&id, INVALID_PARAMS, NO_SESSION),
        }
    }
    drop(teardown);
    code
}

fn prompt_wait(env: &dyn Env) -> Duration {
    env.get("NOTCHLING_AGENT_PROMPT_WAIT_MS")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|ms| *ms > 0)
        .map_or(WAIT, |ms| Duration::from_millis(ms).min(WAIT_MAX))
}

struct Teardown {
    state: Arc<State>,
    stop: Arc<AtomicBool>,
    watcher: Option<std::thread::JoinHandle<()>>,
    conn: Connection,
    out: Out,
}

impl Drop for Teardown {
    fn drop(&mut self) {
        self.state.close();
        let closing = self.state.live().take();
        if let Some(live) = &closing {
            live.mailbox.drop_all("session_closed");
        }
        self.stop.store(true, Ordering::SeqCst);
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
        self.out.finish();
        self.conn.close();
    }
}

fn watch(
    signal: &Arc<AtomicBool>,
    stop: &Arc<AtomicBool>,
    state: &Arc<State>,
    tx: Sender<Msg>,
) -> std::thread::JoinHandle<()> {
    let (signal, stop, state) = (signal.clone(), stop.clone(), state.clone());
    std::thread::spawn(move || {
        while !stop.load(Ordering::SeqCst) {
            if signal.load(Ordering::SeqCst) {
                state.close();
                let _ = tx.send(Msg::Exit);
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    })
}

fn host(
    prepared: Prepared,
    out: &Out,
    state: &Arc<State>,
    rx: &Receiver<Msg>,
    request: &Value,
    method: &str,
) {
    let id = prepared.id.clone();
    let window = prepared.config.window;
    let mut session = Session::new(
        &prepared.provider,
        &prepared.registry,
        prepared.config.clone(),
        prepared.cwd.clone(),
        prepared.writer,
        prepared.masker.clone(),
    )
    .with_sandbox(prepared.sandbox)
    .with_id(&id)
    .with_input(
        prepared.effort,
        prepared.profile,
        prepared.images,
        &prepared.home,
        &prepared.default_home,
    )
    .with_skills(&prepared.skills)
    .with_permissions(
        Permissions::new(prepared.mode, Some(prepared.prompter.clone())).with_rules(prepared.rules),
    );
    for note in &prepared.notes {
        out.notify(
            "_notchling/note",
            json!({"sessionId": id, "kind": "mcp", "text": note}),
        );
    }
    state.named(&id);
    let mailbox = session.mailbox();
    if let Some(models) = &prepared.models {
        mailbox.set_models(models.clone());
    }
    let records = prepared.records.as_deref();
    if let Some(records) = records {
        session.resume(records);
    }
    let (seen, lost) = records.map(seen_outboxes).unwrap_or_default();
    mailbox.forget(&lost, LOST);
    *state.live() = Some(Live {
        id: id.clone(),
        mailbox: mailbox.clone(),
        model: prepared.config.model.clone(),
        mode: prepared.mode,
        effort: prepared.effort,
        seen,
    });
    let mut result = json!({
        "sessionId": id,
        "configOptions": wire::options(
            &prepared.config.model,
            prepared.mode,
            prepared.effort,
            prepared.models.as_deref().unwrap_or_default(),
        ),
    });
    if method == "session/load" {
        result.as_object_mut().map(|o| o.remove("sessionId"));
    }
    if let Some(records) = records {
        for update in wire::replay(records) {
            out.notify("session/update", json!({"sessionId": id, "update": update}));
        }
    }
    out.respond(request, result);
    let turns = Turns {
        state,
        id: &id,
        mailbox: &mailbox,
        window,
        echo: &|_| {},
        roaming: false,
    };
    while let Ok(msg) = rx.recv() {
        if !turns.handle(&mut session, msg) {
            break;
        }
        turns.drain(&mut session, out);
    }
    let closing = state.live().take();
    mailbox.drop_all("session_closed");
    drop(closing);
    if let Some(host) = &prepared.host {
        host.shutdown();
    }
}

pub(super) struct Turns<'a> {
    pub(super) state: &'a Arc<State>,
    pub(super) id: &'a str,
    pub(super) mailbox: &'a Mailbox,
    pub(super) window: u64,
    pub(super) echo: &'a dyn Fn(Event<'_>),
    pub(super) roaming: bool,
}

impl Turns<'_> {
    pub(super) fn handle(&self, session: &mut Session, msg: Msg) -> bool {
        let Msg::Request {
            id: rpc,
            method,
            params,
            cancel,
            out,
        } = msg
        else {
            return !matches!(msg, Msg::Exit);
        };
        match (method.as_str(), cancel) {
            ("session/prompt", Some(flag)) => {
                self.state.begin();
                let text = wire::prompt_text(&params);
                let outbox = wire::outbox_of(&params).map(str::to_string);
                if let Some(outbox) = &outbox {
                    if let Some(live) = self.state.live().as_mut() {
                        live.seen
                            .insert(outbox.clone(), format!("u{}", session.turns() + 1));
                    }
                }
                let outcome = session.run_with_outbox(&text, outbox.as_deref(), &flag, &mut |e| {
                    (self.echo)(e);
                    wire::event(&self.here(&out), self.id, self.window, e)
                });
                self.state.finish(
                    || self.mailbox.has_pending(),
                    self.ended_note(Some(&outcome)),
                    || answer(&out, &rpc, &outcome),
                );
            }
            ("initialize", _) => out.respond(&rpc, wire::initialize()),
            _ => out.respond_error(
                &rpc,
                INVALID_PARAMS,
                "One session runs in this process: it is already open.",
            ),
        }
        true
    }

    pub(super) fn drain(&self, session: &mut Session, out: &Out) -> bool {
        let mut ran = false;
        while let Some(flag) = self.state.begin_queued() {
            ran = true;
            let outcome = session.run_next(&flag, &mut |e| {
                (self.echo)(e);
                wire::event(&self.here(out), self.id, self.window, e)
            });
            self.ended(outcome.as_ref());
        }
        ran
    }

    fn here(&self, out: &Out) -> Out {
        match self.roaming {
            true => self.state.listener().unwrap_or_else(Out::silent),
            false => out.clone(),
        }
    }

    fn ended_note(&self, outcome: Option<&Outcome>) -> Value {
        match outcome {
            Some(outcome) => json!({
                "sessionId": self.id,
                "stopReason": wire::stop_reason(outcome.stop),
                "error": outcome.error,
                "usage": wire::usage(outcome),
            }),
            None => json!({"sessionId": self.id, "stopReason": "cancelled", "error": null}),
        }
    }

    pub(super) fn ended(&self, outcome: Option<&Outcome>) {
        self.state.finish(
            || self.mailbox.has_pending(),
            self.ended_note(outcome),
            || {},
        );
    }
}

fn answer(out: &Out, rpc: &Value, outcome: &Outcome) {
    match outcome.stop {
        crate::run::Stop::Error => out.respond_error(
            rpc,
            FAILED,
            outcome.error.as_deref().unwrap_or("The turn failed."),
        ),
        _ => out.respond(
            rpc,
            json!({
                "stopReason": wire::stop_reason(outcome.stop),
                "usage": wire::usage(outcome),
            }),
        ),
    }
}

pub(super) fn seen_outboxes(records: &[Record]) -> (HashMap<String, String>, Vec<String>) {
    let mut seen: HashMap<String, String> = HashMap::new();
    let mut waiting: Vec<(String, Option<String>)> = Vec::new();
    for record in records {
        match &record.line {
            Line::Queued { id, outbox, .. } => {
                waiting.push((id.clone(), outbox.clone()));
                if let Some(outbox) = outbox {
                    seen.insert(outbox.clone(), id.clone());
                }
            }
            Line::User { id, outbox, .. } => {
                waiting.retain(|(queued, _)| queued != id);
                if let Some(outbox) = outbox {
                    seen.insert(outbox.clone(), id.clone());
                }
            }
            Line::Dropped { id, .. } => {
                waiting.retain(|(queued, _)| queued != id);
                seen.retain(|_, known| known != id);
            }
            _ => {}
        }
    }
    for (_, outbox) in &waiting {
        if let Some(outbox) = outbox {
            seen.remove(outbox);
        }
    }
    (seen, waiting.into_iter().map(|(id, _)| id).collect())
}

#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
