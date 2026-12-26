use super::super::out::Out;
use super::*;
use crate::secrets::Masker;
use notchling_engine::tools::acp::{pipe, Handler, Spawned, Spawner};
use notchling_engine::tools::notchling_agent::lease::sock_path;
use notchling_engine::tools::notchling_agent::runner::{Runner, Stage};
use notchling_engine::tools::notchling_agent::sink::{Change, Sink, Timing};
use notchling_engine::tools::notchling_agent::socket::{SockSource, SocketDial};
use serde_json::{json, Value};
use std::os::unix::net::UnixListener;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(10);

struct Terminal {
    release: Mutex<Option<Receiver<()>>>,
    answer: Answer,
    abort: Arc<AtomicBool>,
}

impl Prompter for Terminal {
    fn confirm(&self, _tool: &str, _detail: &str) -> Answer {
        let release = self.release.lock().unwrap().take();
        if let Some(release) = release {
            let until = std::time::Instant::now() + LIMIT;
            while std::time::Instant::now() < until && !self.abort.load(Ordering::SeqCst) {
                match release.recv_timeout(Duration::from_millis(10)) {
                    Ok(()) => return self.answer,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            return Answer::No;
        }
        self.answer
    }

    fn ask(&self, _question: &str, _options: &[String]) -> Option<String> {
        None
    }
}

struct Chat {
    conn: Mutex<Option<Connection>>,
    reply: Option<Value>,
    told: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    asked: Mutex<Option<std::sync::mpsc::Sender<String>>>,
}

impl Handler for Chat {
    fn notification(&self, method: &str, _params: &Value) {
        if let Some(told) = self.told.lock().unwrap().as_ref() {
            let _ = told.send(method.to_string());
        }
    }

    fn request(&self, id: &Value, method: &str, _params: &Value) {
        if let Some(asked) = self.asked.lock().unwrap().as_ref() {
            let _ = asked.send(method.to_string());
        }
        if let (Some(reply), Some(conn)) = (&self.reply, self.conn.lock().unwrap().as_ref()) {
            conn.respond(id, reply.clone());
        }
    }

    fn exit(&self, _message: Option<String>) {}
}

struct Rig {
    joint: Joint,
    conn: Connection,
    far: Connection,
    hushed: Arc<Mutex<Vec<bool>>>,
    noted: Arc<Mutex<Vec<String>>>,
    gated: Arc<AtomicBool>,
}

fn rig(terminal: Terminal, reply: Option<Value>, connected: bool) -> Rig {
    rig_with(
        terminal,
        reply,
        connected,
        Duration::from_secs(30),
        None,
        None,
    )
}

fn rig_with(
    terminal: Terminal,
    reply: Option<Value>,
    connected: bool,
    wait: Duration,
    told: Option<std::sync::mpsc::Sender<String>>,
    asked: Option<std::sync::mpsc::Sender<String>>,
) -> Rig {
    let (agent, client) = pipe::pair();
    let conn = Connection::over(agent.reader, agent.writer, "agent");
    let far = Connection::over(client.reader, client.writer, "chat");
    let chat = Arc::new(Chat {
        conn: Mutex::new(Some(far.clone())),
        reply,
        told: Mutex::new(told),
        asked: Mutex::new(asked),
    });
    conn.start(Arc::new(Chat {
        conn: Mutex::new(None),
        reply: None,
        told: Mutex::new(None),
        asked: Mutex::new(None),
    }));
    far.start(chat);
    let settled = Arc::new(AtomicBool::new(false));
    let gone: super::super::prompter::Gone = {
        let settled = settled.clone();
        Arc::new(move || settled.load(Ordering::SeqCst))
    };
    let prompter = Arc::new(AcpPrompter::new(
        conn.clone(),
        Out::over(&conn),
        "s1",
        &Masker::none(),
        gone,
        wait,
    ));
    let slot: Slot = Arc::default();
    let gated = Arc::new(AtomicBool::new(false));
    if connected {
        *slot.lock().unwrap() = Some(Far {
            prompter,
            conn: conn.clone(),
            gated: gated.clone(),
        });
    }
    let (hushed, noted) = (
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let (h, n) = (hushed.clone(), noted.clone());
    let abort = terminal.abort.clone();
    let joint = Joint::new(
        Arc::new(terminal),
        slot,
        settled,
        Box::new(move |on| {
            if on {
                abort.store(true, Ordering::SeqCst);
            }
            h.lock().unwrap().push(on)
        }),
        Box::new(move |text| n.lock().unwrap().push(text.to_string())),
    );
    Rig {
        joint,
        conn,
        far,
        hushed,
        noted,
        gated,
    }
}

fn typed(answer: Answer) -> Terminal {
    Terminal {
        release: Mutex::new(None),
        answer,
        abort: Arc::default(),
    }
}

fn held(answer: Answer) -> (Terminal, std::sync::mpsc::Sender<()>) {
    let (tx, rx) = std::sync::mpsc::channel();
    (
        Terminal {
            release: Mutex::new(Some(rx)),
            answer,
            abort: Arc::default(),
        },
        tx,
    )
}

fn selected(option: &str) -> Value {
    json!({"outcome": {"outcome": "selected", "optionId": option}})
}

#[test]
fn with_no_chat_attached_the_terminal_answers_alone() {
    let rig = rig(typed(Answer::Yes), None, false);
    assert_eq!(rig.joint.confirm("Write", "a.txt"), Answer::Yes);
    assert!(rig.hushed.lock().unwrap().is_empty());
    assert!(rig.noted.lock().unwrap().is_empty());
}

#[test]
fn the_terminal_answering_first_settles_chats_card() {
    let (terminal, release) = held(Answer::Yes);
    let rig = rig(terminal, None, true);
    release.send(()).unwrap();
    assert_eq!(rig.joint.confirm("Write", "a.txt"), Answer::Yes);
    assert!(rig.joint.settled.load(Ordering::SeqCst));
    assert_eq!(*rig.hushed.lock().unwrap(), [false]);
    assert!(rig.noted.lock().unwrap().is_empty());
    rig.conn.close();
    rig.far.close();
}

#[test]
fn chat_answering_first_hushes_the_terminal_and_says_so() {
    let (terminal, _release) = held(Answer::Yes);
    let rig = rig(terminal, Some(selected("allow_session")), true);
    assert_eq!(rig.joint.confirm("Write", "a.txt"), Answer::Session);
    assert_eq!(*rig.hushed.lock().unwrap(), [true, false]);
    assert_eq!(*rig.noted.lock().unwrap(), ["Answered from Chat."]);
    rig.conn.close();
    rig.far.close();
}

#[test]
fn an_answer_from_a_closed_chat_is_ignored() {
    let (terminal, release) = held(Answer::Yes);
    let rig = rig(terminal, None, true);
    rig.far.close();
    let until = std::time::Instant::now() + LIMIT;
    while !rig.conn.is_closed() {
        assert!(std::time::Instant::now() < until, "the pipe never closed");
        std::thread::sleep(Duration::from_millis(10));
    }
    release.send(()).unwrap();
    assert_eq!(rig.joint.confirm("Write", "a.txt"), Answer::Yes);
    assert!(rig.noted.lock().unwrap().is_empty());
}

struct Released {
    rx: Mutex<Receiver<String>>,
    answer: Answer,
}

impl Prompter for Released {
    fn confirm(&self, _tool: &str, _detail: &str) -> Answer {
        let rx = self.rx.lock().unwrap();
        match rx.recv_timeout(LIMIT) {
            Ok(_) => self.answer,
            Err(_) => Answer::No,
        }
    }

    fn ask(&self, _question: &str, _options: &[String]) -> Option<String> {
        None
    }
}

#[test]
fn a_chat_that_never_answers_leaves_the_question_to_the_terminal() {
    let (told, heard) = std::sync::mpsc::channel();
    let rig = rig_with(
        typed(Answer::No),
        None,
        true,
        Duration::from_millis(50),
        Some(told),
        None,
    );
    let joint = Joint::new(
        Arc::new(Released {
            rx: Mutex::new(heard),
            answer: Answer::Yes,
        }),
        rig.joint.slot.clone(),
        rig.joint.settled.clone(),
        Box::new(|_| {}),
        Box::new({
            let noted = rig.noted.clone();
            move |text| noted.lock().unwrap().push(text.to_string())
        }),
    );
    assert_eq!(joint.confirm("Write", "a.txt"), Answer::Yes);
    assert!(rig.noted.lock().unwrap().is_empty());
    rig.conn.close();
    rig.far.close();
}

struct Later {
    asked: Mutex<Receiver<String>>,
}

impl Later {
    fn wait(&self) {
        let rx = self.asked.lock().unwrap();
        rx.recv_timeout(LIMIT).expect("chat was never asked");
        std::thread::sleep(Duration::from_millis(400));
    }
}

impl Prompter for Later {
    fn confirm(&self, _tool: &str, _detail: &str) -> Answer {
        self.wait();
        Answer::Yes
    }

    fn ask(&self, _question: &str, _options: &[String]) -> Option<String> {
        self.wait();
        Some("typed".to_string())
    }
}

#[test]
fn a_time_out_on_chats_side_leaves_the_terminal_waiting() {
    let mut denied = selected("reject_once");
    denied["_meta"] = json!({"notchling": {"unanswered": true}});
    let nothing = json!({"_meta": {"notchling": {"unanswered": true}}});
    for (reply, question) in [(denied, false), (nothing, true)] {
        let (asked, arrived) = std::sync::mpsc::channel();
        let rig = rig_with(
            typed(Answer::No),
            Some(reply),
            true,
            Duration::from_secs(30),
            None,
            Some(asked),
        );
        let joint = Joint::new(
            Arc::new(Later {
                asked: Mutex::new(arrived),
            }),
            rig.joint.slot.clone(),
            rig.joint.settled.clone(),
            Box::new(|_| {}),
            Box::new({
                let noted = rig.noted.clone();
                move |text| noted.lock().unwrap().push(text.to_string())
            }),
        );
        if question {
            assert_eq!(joint.ask("Which?", &[]).as_deref(), Some("typed"));
        } else {
            assert_eq!(joint.confirm("Write", "a.txt"), Answer::Yes);
        }
        assert!(rig.noted.lock().unwrap().is_empty());
        rig.conn.close();
        rig.far.close();
    }
}

struct Waiting(Mutex<Receiver<()>>);

impl Waiting {
    fn wait(&self) {
        let _ = self.0.lock().unwrap().recv_timeout(LIMIT);
    }
}

impl Prompter for Waiting {
    fn confirm(&self, _tool: &str, _detail: &str) -> Answer {
        self.wait();
        Answer::Yes
    }

    fn ask(&self, _question: &str, _options: &[String]) -> Option<String> {
        self.wait();
        Some("typed".to_string())
    }
}

struct Daemon(Connection);

impl Handler for Daemon {
    fn notification(&self, _method: &str, _params: &Value) {}

    fn request(&self, id: &Value, _method: &str, _params: &Value) {
        self.0.respond(id, json!({}));
    }

    fn exit(&self, _message: Option<String>) {}
}

struct NoSpawn;

impl Spawner for NoSpawn {
    fn spawn(&self, _: &str, _: &[String], _: &str) -> Result<Spawned, String> {
        Err("nothing is spawned here".to_string())
    }
}

struct Unheard;

impl Sink for Unheard {
    fn changed(&self, _session: &str, _change: Change) {}
}

fn until(what: &str, done: impl Fn() -> bool) {
    let until = std::time::Instant::now() + LIMIT;
    while !done() {
        assert!(std::time::Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_daemon_closing_its_host_leaves_the_terminal_waiting() {
    for question in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let path = sock_path(home.path(), "s1").unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let listener = UnixListener::bind(path).unwrap();
        let attached = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let source = SockSource::new(&stream).unwrap();
            let conn = Connection::over(source, stream, "daemon");
            conn.notify("_notchling/attached", json!({}));
            conn.start(Arc::new(Daemon(conn.clone())));
            conn
        });
        let runner = Runner::new(
            Arc::new(NoSpawn),
            Some("agent".to_string()),
            Arc::new(Unheard),
            Arc::new(|| 1_000.0),
            Timing::default(),
        )
        .with_dial(Arc::new(SocketDial::new(home.path())));
        runner.open("s1", "/work").unwrap();
        let conn = attached.join().unwrap();
        until("the session to load", || {
            matches!(runner.stage("s1"), Some(Stage::Ready(_)))
        });
        let settled = Arc::new(AtomicBool::new(false));
        let gone: super::super::prompter::Gone = {
            let settled = settled.clone();
            Arc::new(move || settled.load(Ordering::SeqCst))
        };
        let slot: Slot = Arc::default();
        *slot.lock().unwrap() = Some(Far {
            prompter: Arc::new(AcpPrompter::new(
                conn.clone(),
                Out::over(&conn),
                "s1",
                &Masker::none(),
                gone,
                LIMIT,
            )),
            conn: conn.clone(),
            gated: Arc::default(),
        });
        let (release, released) = std::sync::mpsc::channel();
        let noted = Arc::new(Mutex::new(Vec::new()));
        let told = noted.clone();
        let joint = Joint::new(
            Arc::new(Waiting(Mutex::new(released))),
            slot,
            settled,
            Box::new(|_| {}),
            Box::new(move |text| told.lock().unwrap().push(text.to_string())),
        );
        std::thread::scope(|scope| {
            let asked = scope.spawn(|| {
                if question {
                    joint.ask("Which?", &[]).unwrap_or_default()
                } else {
                    format!("{:?}", joint.confirm("Write", "a.txt"))
                }
            });
            if question {
                std::thread::sleep(Duration::from_millis(300));
            } else {
                until("the card", || runner.permission("s1").is_some());
            }
            runner.close("s1");
            until("the daemon to hang up", || conn.is_closed());
            std::thread::sleep(Duration::from_millis(300));
            release.send(()).unwrap();
            let expected = if question { "typed" } else { "Yes" };
            assert_eq!(asked.join().unwrap(), expected);
        });
        assert!(noted.lock().unwrap().is_empty());
    }
}

#[test]
fn whichever_side_wins_chat_is_never_left_believing_it_did_not() {
    let (told, heard) = std::sync::mpsc::channel();
    let (asked, arrived) = std::sync::mpsc::channel();
    let rig = rig_with(
        typed(Answer::No),
        Some(selected("allow_session")),
        true,
        Duration::from_secs(30),
        Some(told),
        Some(asked),
    );
    let joint = Joint::new(
        Arc::new(Released {
            rx: Mutex::new(arrived),
            answer: Answer::Yes,
        }),
        rig.joint.slot.clone(),
        rig.joint.settled.clone(),
        Box::new(|_| {}),
        Box::new({
            let noted = rig.noted.clone();
            move |text| noted.lock().unwrap().push(text.to_string())
        }),
    );
    match joint.confirm("Write", "a.txt") {
        Answer::Session => assert_eq!(*rig.noted.lock().unwrap(), ["Answered from Chat."]),
        Answer::Yes => {
            let said = heard.recv_timeout(LIMIT).expect("chat was never told");
            assert_eq!(said, "_notchling/prompt_withdrawn");
        }
        other => panic!("{other:?}"),
    }
    rig.conn.close();
    rig.far.close();
}

fn ended() -> notchling_engine::checks::turn_gate::TurnEnd {
    notchling_engine::checks::turn_gate::TurnEnd {
        provider: notchling_engine::checks::turn_gate::GateTool::Notchling,
        session: "s1".into(),
        project: "/tmp/p".into(),
        changed_files: Vec::new(),
        retry: false,
    }
}

fn failing() -> Value {
    json!({"verdict": "fail", "feedback": "tests fail", "attempt": 1, "max": 2})
}

#[test]
fn an_attached_daemon_that_did_not_offer_a_gate_is_never_asked() {
    let (asked, arrived) = std::sync::mpsc::channel();
    let rig = rig_with(
        typed(Answer::Yes),
        Some(failing()),
        true,
        Duration::from_secs(30),
        None,
        Some(asked),
    );
    assert!(rig.joint.turn_gate(&ended()).is_none());
    assert!(arrived.recv_timeout(Duration::from_millis(200)).is_err());
    rig.conn.close();
    rig.far.close();
}

#[test]
fn an_attached_daemon_that_offered_a_gate_gives_the_verdict() {
    let (asked, arrived) = std::sync::mpsc::channel();
    let rig = rig_with(
        typed(Answer::Yes),
        Some(failing()),
        true,
        Duration::from_secs(30),
        None,
        Some(asked),
    );
    rig.gated.store(true, Ordering::SeqCst);
    let verdict = rig.joint.turn_gate(&ended()).expect("a verdict");
    assert_eq!(verdict.again(), Some("tests fail"));
    assert_eq!(arrived.recv_timeout(LIMIT).unwrap(), "_notchling/gate");
    rig.conn.close();
    rig.far.close();
}
