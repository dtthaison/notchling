use super::joint::{Far, Joint, Slot};
use super::out::Out;
use super::prompter::{AcpPrompter, Gone, WAIT};
use super::server::{seen_outboxes, start, Front, Live, Msg, State, Turns};
use super::socket::Listening;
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
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const REJOIN: Duration = Duration::from_secs(2);
const ATTACHED: &str = "{\"jsonrpc\":\"2.0\",\"method\":\"_notchling/attached\",\"params\":{}}\n";
const BUSY: &str = "{\"jsonrpc\":\"2.0\",\"method\":\"_notchling/busy\",\"params\":{}}\n";

struct Client {
    number: u64,
    out: Out,
}

struct Shared {
    client: Mutex<Option<Client>>,
    freed: Condvar,
    slot: Slot,
    count: AtomicU64,
}

pub struct Attach {
    state: Arc<State>,
    rx: Receiver<Msg>,
    shared: Arc<Shared>,
    id: String,
    window: u64,
    listening: Option<Listening>,
}

pub struct Wiring<'a> {
    pub home: &'a Path,
    pub session: &'a Session<'a>,
    pub window: u64,
    pub masker: &'a Masker,
    pub records: Option<&'a [Record]>,
    pub mode: Mode,
    pub cancel: Arc<AtomicBool>,
    pub terminal: Arc<dyn Prompter>,
    pub hush: Box<dyn Fn(bool) + Send + Sync>,
    pub note: Box<dyn Fn(&str) + Send + Sync>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Client>> {
        self.client.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn release(&self, number: u64) {
        let client = self.lock();
        if client.as_ref().is_some_and(|c| c.number == number) {
            self.end(client);
        }
    }

    fn close_all(&self) {
        self.end(self.lock());
    }

    fn end(&self, mut client: std::sync::MutexGuard<'_, Option<Client>>) {
        let gone = client.take();
        let far = self.slot.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.freed.notify_all();
        drop(client);
        if let Some(gone) = gone {
            gone.out.finish();
        }
        if let Some(far) = far {
            far.conn.close();
        }
    }
}

fn join(
    stream: std::os::unix::net::UnixStream,
    shared: &Arc<Shared>,
    state: &Arc<State>,
    tx: &std::sync::mpsc::Sender<Msg>,
    session: (&str, &Masker),
    settled: &Arc<AtomicBool>,
) {
    let client = shared.lock();
    let (mut client, _) = shared
        .freed
        .wait_timeout_while(client, REJOIN, |c| c.is_some())
        .unwrap_or_else(|e| e.into_inner());
    if client.is_some() {
        let _ = (&stream).write_all(BUSY.as_bytes());
        return;
    }
    if (&stream).write_all(ATTACHED.as_bytes()).is_err() {
        return;
    }
    let Ok(source) = SockSource::new(&stream) else {
        return;
    };
    let conn = Connection::over(source, stream, "The Chat client");
    let out = Out::over(&conn);
    let number = shared.count.fetch_add(1, Ordering::SeqCst);
    let gone: Gone = {
        let (state, settled) = (state.clone(), settled.clone());
        Arc::new(move || state.interrupted() || settled.load(Ordering::SeqCst))
    };
    let prompter = Arc::new(AcpPrompter::new(
        conn.clone(),
        out.clone(),
        session.0,
        session.1,
        gone,
        WAIT,
    ));
    *client = Some(Client {
        number,
        out: out.clone(),
    });
    *shared.slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Far {
        prompter,
        conn: conn.clone(),
    });
    let leaving = shared.clone();
    conn.start(Arc::new(Front {
        out,
        tx: Mutex::new(tx.clone()),
        state: state.clone(),
        signal: state.signal.clone(),
        detach: Some(Box::new(move || leaving.release(number))),
    }));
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
            terminal,
            hush,
            note,
        } = wiring;
        let state = Arc::new(State::bound(Arc::new(AtomicBool::new(false)), cancel));
        let mailbox = session.mailbox();
        let (seen, lost) = records.map(seen_outboxes).unwrap_or_default();
        mailbox.forget(&lost, "host_gone");
        *state.live() = Some(Live {
            id: id.to_string(),
            mailbox,
            model: session.model().to_string(),
            mode,
            effort: session.effort(),
            seen,
        });
        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            client: Mutex::new(None),
            freed: Condvar::new(),
            slot: Slot::default(),
            count: AtomicU64::new(0),
        });
        let settled = Arc::new(AtomicBool::new(false));
        let joint = Arc::new(Joint::new(
            terminal,
            shared.slot.clone(),
            settled.clone(),
            hush,
            note,
        ));
        let (st, sh, name, mask) = (
            state.clone(),
            shared.clone(),
            id.to_string(),
            masker.clone(),
        );
        let listening = Listening::bind(home, id, move |stream| {
            join(stream, &sh, &st, &tx, (&name, &mask), &settled)
        })?;
        let prompter: Arc<dyn Prompter> = joint;
        Some((
            Attach {
                state,
                rx,
                shared,
                id: id.to_string(),
                window,
                listening: Some(listening),
            },
            prompter,
        ))
    }

    pub fn socket(&self) -> Option<&Path> {
        self.listening.as_ref().map(Listening::path)
    }

    fn out(&self) -> Out {
        self.shared
            .lock()
            .as_ref()
            .map_or_else(Out::silent, |c| c.out.clone())
    }

    fn sync(&self, session: &mut Session) -> bool {
        session.apply_pending();
        let mut live = self.state.live();
        let Some(live) = live.as_mut() else {
            return false;
        };
        let changed = live.model != session.model()
            || live.mode != session.mode()
            || live.effort != session.effort();
        live.model = session.model().to_string();
        live.mode = session.mode();
        live.effort = session.effort();
        changed
    }

    fn turns<'a>(
        &'a self,
        mailbox: &'a Mailbox,
        echo: &'a dyn Fn(Event<'_>),
        current: &'a dyn Fn() -> Out,
    ) -> Turns<'a> {
        Turns {
            state: &self.state,
            id: &self.id,
            mailbox,
            window: self.window,
            echo,
            current: Some(current),
        }
    }
}

impl Remote for Attach {
    fn pump(&self, session: &mut Session, echo: &dyn Fn(Event<'_>)) -> bool {
        self.sync(session);
        let mailbox = session.mailbox();
        let current = || self.out();
        let turns = self.turns(&mailbox, echo, &current);
        let mut ran = false;
        while let Ok(msg) = self.rx.try_recv() {
            ran |= matches!(&msg, Msg::Request { method, .. } if method == "session/prompt");
            turns.handle(session, msg);
            ran |= turns.drain(session, &self.out());
        }
        ran |= turns.drain(session, &self.out());
        ran
    }

    fn begin_turn(&self) -> bool {
        if self.state.claim().is_none() {
            return false;
        }
        self.state.begin();
        start(&self.out(), &self.id);
        true
    }

    fn queue(&self, session: &mut Session, text: &str) -> bool {
        let mailbox = session.mailbox();
        let out = self.out();
        self.state
            .queue(
                || mailbox.queue(text, "terminal", None),
                |_, starts| {
                    if starts {
                        start(&out, &self.id);
                    }
                },
            )
            .is_some()
    }

    fn retuned(&self, session: &mut Session) {
        if !self.sync(session) {
            return;
        }
        let models = session.mailbox().models().unwrap_or_default();
        let options = wire::options(session.model(), session.mode(), session.effort(), &models);
        self.out().notify(
            "session/update",
            json!({"sessionId": self.id, "update": {"sessionUpdate": "config_option_update", "configOptions": options}}),
        );
    }

    fn show(&self, event: Event<'_>) {
        wire::event(&self.out(), &self.id, self.window, event);
    }

    fn end_turn(&self, session: &mut Session, outcome: &Outcome, echo: &dyn Fn(Event<'_>)) {
        let mailbox = session.mailbox();
        let current = || self.out();
        let turns = self.turns(&mailbox, echo, &current);
        let out = self.out();
        turns.ended(&out, Some(outcome));
        turns.drain(session, &out);
    }
}

impl Drop for Attach {
    fn drop(&mut self) {
        self.state.close();
        drop(self.listening.take());
        self.shared.close_all();
        if let Some(live) = self.state.live().take() {
            live.mailbox.drop_all("session_closed");
        }
    }
}

#[cfg(test)]
#[path = "attach_tests.rs"]
mod tests;
