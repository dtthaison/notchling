use super::joint::{Far, Joint, Slot};
use super::out::Out;
use super::prompter::{AcpPrompter, Gone, WAIT};
use super::server::{seen_outboxes, start, Front, Live, Msg, State, Turns};
use super::socket::Listening;
use super::wire;
use crate::permission::Prompter;
use crate::repl::Remote;
use crate::run::{Event, Mailbox, Outcome, Session};
use crate::secrets::Masker;
use crate::transcript::Record;
use notchling_engine::tools::acp::Connection;
use notchling_engine::tools::notchling_agent::socket::SockSource;
use serde_json::json;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};

const NOT_THIS: &str = "That is not this session.";

struct Client {
    number: u64,
    out: Out,
}

struct Shared {
    client: Mutex<Option<Client>>,
    slot: Slot,
    count: AtomicU64,
}

pub struct Attach {
    state: Arc<State>,
    rx: Receiver<Msg>,
    shared: Arc<Shared>,
    id: String,
    window: u64,
    _listening: Listening,
}

pub struct Wiring<'a> {
    pub home: &'a Path,
    pub session: &'a Session<'a>,
    pub window: u64,
    pub masker: &'a Masker,
    pub records: Option<&'a [Record]>,
    pub terminal: Arc<dyn Prompter>,
    pub hush: Box<dyn Fn(bool) + Send + Sync>,
    pub note: Box<dyn Fn(&str) + Send + Sync>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Client>> {
        self.client.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn release(&self, number: u64) {
        let mut client = self.lock();
        if client.as_ref().is_some_and(|c| c.number == number) {
            *client = None;
            *self.slot.lock().unwrap_or_else(|e| e.into_inner()) = None;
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
    let mut client = shared.lock();
    if client.is_some() {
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
            terminal,
            hush,
            note,
        } = wiring;
        let state = Arc::new(State::signalled(Arc::new(AtomicBool::new(false))));
        let mailbox = session.mailbox();
        let (seen, lost) = records.map(seen_outboxes).unwrap_or_default();
        mailbox.forget(&lost, "host_gone");
        *state.live() = Some(Live {
            id: id.to_string(),
            mailbox,
            model: session.model().to_string(),
            mode: session.mode(),
            effort: session.effort(),
            seen,
        });
        let (tx, rx) = channel();
        let shared = Arc::new(Shared {
            client: Mutex::new(None),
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
                _listening: listening,
            },
            prompter,
        ))
    }

    pub fn socket(&self) -> &Path {
        self._listening.path()
    }

    fn out(&self) -> Out {
        self.shared
            .lock()
            .as_ref()
            .map_or_else(Out::silent, |c| c.out.clone())
    }

    fn sync(&self, session: &mut Session) {
        session.apply_pending();
        if let Some(live) = self.state.live().as_mut() {
            live.model = session.model().to_string();
            live.mode = session.mode();
            live.effort = session.effort();
        }
    }

    fn turns<'a>(&'a self, mailbox: &'a Mailbox, echo: &'a dyn Fn(Event<'_>)) -> Turns<'a> {
        Turns {
            state: &self.state,
            id: &self.id,
            mailbox,
            window: self.window,
            echo,
        }
    }
}

impl Remote for Attach {
    fn pump(&self, session: &mut Session, echo: &dyn Fn(Event<'_>)) -> bool {
        self.sync(session);
        let mailbox = session.mailbox();
        let turns = self.turns(&mailbox, echo);
        let mut worked = false;
        while let Ok(msg) = self.rx.try_recv() {
            worked = true;
            match msg {
                Msg::Request {
                    id,
                    method,
                    params,
                    out,
                    ..
                } if method == "session/load" => {
                    let named = params.get("sessionId").and_then(|v| v.as_str());
                    if named.is_some_and(|named| named != self.id) {
                        out.respond_error(&id, -32602, NOT_THIS);
                        continue;
                    }
                    let models = mailbox.models().unwrap_or_default();
                    let options =
                        wire::options(session.model(), session.mode(), session.effort(), &models);
                    out.respond(&id, json!({"configOptions": options}));
                }
                other => {
                    turns.handle(session, other);
                }
            }
            worked |= turns.drain(session, &self.out());
        }
        worked |= turns.drain(session, &self.out());
        worked
    }

    fn begin_turn(&self, cancel: &Arc<AtomicBool>) -> bool {
        if !self.state.claim_with(cancel.clone()) {
            return false;
        }
        self.state.begin();
        start(&self.out(), &self.id);
        true
    }

    fn show(&self, event: Event<'_>) {
        wire::event(&self.out(), &self.id, self.window, event);
    }

    fn end_turn(&self, session: &mut Session, outcome: &Outcome, echo: &dyn Fn(Event<'_>)) {
        let mailbox = session.mailbox();
        let turns = self.turns(&mailbox, echo);
        let out = self.out();
        turns.ended(&out, Some(outcome));
        turns.drain(session, &out);
    }
}

impl Drop for Attach {
    fn drop(&mut self) {
        self.state.close();
        if let Some(live) = self.state.live().take() {
            live.mailbox.drop_all("session_closed");
        }
    }
}
