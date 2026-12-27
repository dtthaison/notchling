use super::joint::{Far, Joint, Slot};
use super::out::Out;
use super::prompter::{AcpPrompter, Gone, WAIT};
use super::server::{seen_outboxes, Front, Live, Msg, State};
use super::socket::Listening;
use super::turns::Turns;
use super::wire;
use crate::permission::Mode;
use crate::permission::Prompter;
use crate::repl::Remote;
use crate::run::{Event, Mailbox, Outcome, Session};
use crate::secrets::Masker;
use crate::transcript::Record;
use notchling_engine::tools::acp::Connection;
use notchling_engine::tools::notchling_agent::socket::SockSource;
use serde_json::json;
use std::cell::Cell;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const REJOIN: Duration = Duration::from_secs(2);
const REFUSE_WAIT: Duration = Duration::from_millis(250);
const RELAY: Duration = Duration::from_millis(25);
const LEAVE_FLUSH: Duration = Duration::from_millis(500);
const BUSY: &str = "{\"jsonrpc\":\"2.0\",\"method\":\"_notchling/busy\",\"params\":{}}\n";

struct Client {
    number: u64,
    out: Out,
}

#[derive(Default)]
struct Door {
    client: Option<Client>,
    closed: bool,
    parked: Option<UnixStream>,
    until: Option<Instant>,
    waiters: Vec<JoinHandle<()>>,
}

struct Shared {
    door: Mutex<Door>,
    freed: Condvar,
    slot: Slot,
    count: AtomicU64,
    state: Arc<State>,
    tx: Mutex<Sender<Msg>>,
    id: String,
    masker: Masker,
    settled: Arc<AtomicBool>,
    rejoin: Duration,
}

pub struct Attach {
    state: Arc<State>,
    rx: Receiver<Msg>,
    shared: Arc<Shared>,
    id: String,
    window: u64,
    listed: Cell<bool>,
    listening: Option<Listening>,
    relay: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
}

pub struct Wiring<'a> {
    pub home: &'a Path,
    pub session: &'a Session<'a>,
    pub window: u64,
    pub masker: &'a Masker,
    pub records: Option<&'a [Record]>,
    pub mode: Mode,
    pub cancel: Arc<AtomicBool>,
    pub halt: Arc<AtomicBool>,
    pub terminal: Arc<dyn Prompter>,
    pub hush: Box<dyn Fn(bool) + Send + Sync>,
    pub note: Box<dyn Fn(&str) + Send + Sync>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Door> {
        self.door.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn release(&self, number: u64) {
        let mut door = self.lock();
        if door.client.as_ref().is_some_and(|c| c.number == number) {
            let gone = door.client.take();
            self.end(door, gone);
        }
    }

    fn close_all(&self) {
        let mut door = self.lock();
        door.closed = true;
        let gone = door.client.take();
        let waiters = std::mem::take(&mut door.waiters);
        self.end(door, gone);
        for waiter in waiters {
            let _ = waiter.join();
        }
    }

    fn end(&self, door: MutexGuard<'_, Door>, gone: Option<Client>) {
        let far = self.slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.freed.notify_all();
        drop(door);
        if let Some(gone) = gone {
            self.state.leave(&gone.out);
            gone.out.finish_within(LEAVE_FLUSH);
        }
        if let Some(far) = far {
            far.conn.close();
        }
    }
}

fn refuse(mut stream: &UnixStream) {
    let _ = stream.set_write_timeout(Some(REFUSE_WAIT));
    let _ = stream.write_all(BUSY.as_bytes());
}

fn admit(stream: UnixStream, shared: &Arc<Shared>, mut door: MutexGuard<'_, Door>) {
    let Ok(source) = SockSource::new(&stream) else {
        return;
    };
    let conn = Connection::over(source, stream, "The Chat client");
    let out = Out::over(&conn);
    out.notify("_notchling/attached", json!({}));
    let number = shared.count.fetch_add(1, Ordering::SeqCst);
    let gone: Gone = {
        let (state, settled) = (shared.state.clone(), shared.settled.clone());
        Arc::new(move || state.interrupted() || settled.load(Ordering::SeqCst))
    };
    let prompter = Arc::new(AcpPrompter::new(
        conn.clone(),
        out.clone(),
        &shared.id,
        &shared.masker,
        gone,
        WAIT,
    ));
    door.client = Some(Client {
        number,
        out: out.clone(),
    });
    let gated = Arc::new(AtomicBool::new(false));
    *shared.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Far {
        prompter,
        conn: conn.clone(),
        gated: gated.clone(),
    });
    drop(door);
    let tx = shared.tx.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let leaving = shared.clone();
    conn.start(Arc::new(Front {
        out,
        tx: Mutex::new(tx),
        state: shared.state.clone(),
        signal: shared.state.signal.clone(),
        detach: Some(Box::new(move || leaving.release(number))),
        gated: Some(gated),
    }));
}

fn wait(shared: &Arc<Shared>) {
    let mut door = shared.lock();
    loop {
        let now = Instant::now();
        let left = door.until.map(|until| until.saturating_duration_since(now));
        let left = left.unwrap_or_default();
        if door.closed || door.client.is_none() || left.is_zero() {
            break;
        }
        let woke = shared.freed.wait_timeout(door, left);
        door = woke.unwrap_or_else(|e| e.into_inner()).0;
    }
    let Some(stream) = door.parked.take() else {
        return;
    };
    if door.closed || door.client.is_some() {
        drop(door);
        refuse(&stream);
    } else {
        admit(stream, shared, door);
    }
}

fn join(stream: UnixStream, shared: &Arc<Shared>) {
    let mut door = shared.lock();
    if door.closed {
        return;
    }
    if door.client.is_none() {
        return admit(stream, shared, door);
    }
    door.until = Some(Instant::now() + shared.rejoin);
    if let Some(earlier) = door.parked.replace(stream) {
        drop(door);
        return refuse(&earlier);
    }
    let host = shared.clone();
    match std::thread::Builder::new().spawn(move || wait(&host)) {
        Ok(waiter) => {
            door.waiters.retain(|known| !known.is_finished());
            door.waiters.push(waiter);
        }
        Err(_) => door.parked = None,
    }
}

impl Attach {
    pub fn open(wiring: Wiring<'_>, id: &str) -> Option<(Attach, Arc<dyn Prompter>)> {
        let Wiring {
            home,
            session,
            window,
            masker,
            records,
            mode,
            cancel,
            halt,
            terminal,
            hush,
            note,
        } = wiring;
        let state = Arc::new(State::bound(cancel, halt));
        state.named(id);
        let mailbox = session.mailbox();
        let (seen, lost) = records.map(seen_outboxes).unwrap_or_default();
        mailbox.forget(&lost, "host_gone");
        let listed = mailbox.has_models();
        *state.live() = Some(Live {
            id: id.to_string(),
            mailbox,
            model: session.model().to_string(),
            mode,
            effort: session.effort(),
            seen,
        });
        let (tx, rx) = channel();
        let settled = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Shared {
            door: Mutex::default(),
            freed: Condvar::new(),
            slot: Slot::default(),
            count: AtomicU64::new(0),
            state: state.clone(),
            tx: Mutex::new(tx),
            id: id.to_string(),
            masker: masker.clone(),
            settled: settled.clone(),
            rejoin: REJOIN,
        });
        let joint = Arc::new(Joint::new(
            terminal,
            shared.slot.clone(),
            settled,
            hush,
            note,
        ));
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, watched) = (stop.clone(), state.clone());
        let relay = std::thread::Builder::new().spawn(move || {
            while !stopped.load(Ordering::SeqCst) {
                watched.relay();
                std::thread::sleep(RELAY);
            }
        });
        let relay = relay.ok()?;
        let host = shared.clone();
        let bound = Listening::bind(home, id, move |stream| join(stream, &host));
        let Some(listening) = bound else {
            stop.store(true, Ordering::SeqCst);
            let _ = relay.join();
            return None;
        };
        let prompter: Arc<dyn Prompter> = joint;
        Some((
            Attach {
                state,
                rx,
                shared,
                id: id.to_string(),
                window,
                listed: Cell::new(listed),
                listening: Some(listening),
                relay: Some((stop, relay)),
            },
            prompter,
        ))
    }

    pub fn socket(&self) -> Option<&Path> {
        self.listening.as_ref().map(Listening::path)
    }

    fn out(&self) -> Out {
        self.state.listener().unwrap_or_else(Out::silent)
    }

    fn sync(&self, session: &mut Session) {
        let mut guard = self.state.live();
        session.apply_pending();
        let Some(live) = guard.as_mut() else {
            return;
        };
        let models = live.mailbox.models();
        let listed = models.is_some();
        let same = listed == self.listed.replace(listed)
            && live.model == session.model()
            && live.mode == session.mode()
            && live.effort == session.effort();
        live.model = session.model().to_string();
        live.mode = session.mode();
        live.effort = session.effort();
        if same {
            return;
        }
        let options = wire::options(
            &live.model,
            live.mode,
            live.effort,
            &models.unwrap_or_default(),
        );
        self.out().notify(
            "session/update",
            json!({"sessionId": self.id, "update": {"sessionUpdate": "config_option_update", "configOptions": options}}),
        );
    }

    fn turns<'a>(&'a self, mailbox: &'a Mailbox, echo: &'a dyn Fn(Event<'_>)) -> Turns<'a> {
        Turns {
            state: &self.state,
            id: &self.id,
            mailbox,
            window: self.window,
            echo,
            roaming: true,
        }
    }
}

impl Remote for Attach {
    fn pump(&self, session: &mut Session, echo: &dyn Fn(Event<'_>)) -> bool {
        self.sync(session);
        let mailbox = session.mailbox();
        let turns = self.turns(&mailbox, echo);
        let nobody = Out::silent();
        let mut ran = false;
        while let Ok(msg) = self.rx.try_recv() {
            ran |= matches!(&msg, Msg::Request { method, .. }
                if method == "session/prompt" || method == "session/compact");
            turns.handle(session, msg);
            ran |= turns.drain(session, &nobody);
        }
        ran |= turns.drain(session, &nobody);
        ran
    }

    fn begin_turn(&self) -> Option<Arc<AtomicBool>> {
        self.state.take()
    }

    fn begin_compaction(&self) -> Option<Arc<AtomicBool>> {
        self.state.take_compaction()
    }

    fn end_compaction(
        &self,
        session: &mut Session,
        result: &Result<bool, String>,
        stopped: bool,
        echo: &dyn Fn(Event<'_>),
    ) {
        let mailbox = session.mailbox();
        let turns = self.turns(&mailbox, echo);
        turns.compaction_ended(session, &self.out(), result, stopped, || {});
        turns.drain(session, &Out::silent());
    }

    fn queue(&self, session: &mut Session, text: &str) -> bool {
        let mailbox = session.mailbox();
        self.state
            .queue(
                || mailbox.queue(text, "terminal", None),
                |queued| {
                    mailbox.take_back(queued);
                },
                |_, _| {},
            )
            .is_some()
    }

    fn retuned(&self, session: &mut Session) {
        self.sync(session);
    }

    fn show(&self, event: Event<'_>) {
        wire::event(&self.out(), &self.id, self.window, event);
    }

    fn end_turn(&self, session: &mut Session, outcome: &Outcome, echo: &dyn Fn(Event<'_>)) {
        let mailbox = session.mailbox();
        let turns = self.turns(&mailbox, echo);
        turns.ended(Some(outcome));
        turns.drain(session, &Out::silent());
    }
}

impl Drop for Attach {
    fn drop(&mut self) {
        self.state.close();
        self.shared.close_all();
        drop(self.listening.take());
        if let Some((stop, relay)) = self.relay.take() {
            stop.store(true, Ordering::SeqCst);
            let _ = relay.join();
        }
        if let Some(live) = self.state.live().take() {
            live.mailbox.drop_all("session_closed");
        }
    }
}

#[cfg(test)]
#[path = "attach_tests.rs"]
mod tests;
