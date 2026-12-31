#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::cli::{self, Deps};
use notchling_agent::secrets::MapEnv;
use notchling_engine::providers::http_stream::{
    HttpStream, ScriptedAnswer, ScriptedStream, StreamRequest, StreamResponse,
};
use notchling_engine::tools::acp::{Connection, Handler};
use notchling_engine::tools::notchling_agent::socket::{connect, SockSource};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);

#[derive(Clone, Default)]
struct Screen(Arc<Mutex<Vec<u8>>>);

impl Write for Screen {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Screen {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).to_string()
    }
}

struct Keys {
    rx: Receiver<Vec<u8>>,
    left: Vec<u8>,
}

impl Read for Keys {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left.is_empty() {
            match self.rx.recv() {
                Ok(bytes) => self.left = bytes,
                Err(_) => return Ok(0),
            }
        }
        let n = buf.len().min(self.left.len());
        buf[..n].copy_from_slice(&self.left[..n]);
        self.left.drain(..n);
        Ok(n)
    }
}

struct Client {
    conn: OnceLock<Connection>,
    scripted: Mutex<HashMap<String, VecDeque<Value>>>,
    notes: Mutex<Vec<(String, Value)>>,
    arrived: Mutex<Sender<(Value, String, Value)>>,
}

impl Handler for Client {
    fn notification(&self, method: &str, params: &Value) {
        self.notes
            .lock()
            .unwrap()
            .push((method.to_string(), params.clone()));
    }

    fn request(&self, id: &Value, method: &str, params: &Value) {
        let next = self
            .scripted
            .lock()
            .unwrap()
            .get_mut(method)
            .and_then(VecDeque::pop_front);
        match next {
            Some(result) => self.conn.get().unwrap().respond(id, result),
            None => {
                let _ = self.arrived.lock().unwrap().send((
                    id.clone(),
                    method.to_string(),
                    params.clone(),
                ));
            }
        }
    }

    fn exit(&self, _message: Option<String>) {}
}

struct Chat {
    conn: Connection,
    client: Arc<Client>,
    held: Receiver<(Value, String, Value)>,
}

impl Chat {
    fn attach(home: &Path, id: &str) -> Chat {
        let until = Instant::now() + WAIT;
        let stream = loop {
            if let Some(stream) = connect(home, id) {
                break stream;
            }
            assert!(Instant::now() < until, "the socket did not take us");
            std::thread::sleep(Duration::from_millis(10));
        };
        let source = SockSource::new(&stream).unwrap();
        let conn = Connection::over(source, stream, "chat");
        let (tx, held) = channel();
        let client = Arc::new(Client {
            conn: OnceLock::new(),
            scripted: Mutex::new(HashMap::new()),
            notes: Mutex::new(Vec::new()),
            arrived: Mutex::new(tx),
        });
        client.conn.set(conn.clone()).ok();
        conn.start(client.clone());
        Chat { conn, client, held }
    }

    fn call(&self, method: &str, params: Value) -> Receiver<Result<Value, String>> {
        let (tx, rx) = channel();
        self.conn.request(
            method,
            params,
            Box::new(move |result| {
                let _ = tx.send(result);
            }),
        );
        rx
    }

    fn ask(&self, method: &str, params: Value) -> Result<Value, String> {
        self.call(method, params)
            .recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("{method} never answered"))
    }

    fn open(&self, id: &str) {
        self.ask("initialize", json!({"protocolVersion": 1}))
            .unwrap();
        self.ask(
            "session/load",
            json!({"sessionId": id, "cwd": "/", "mcpServers": []}),
        )
        .unwrap();
    }

    fn hold(&self) -> (Value, String, Value) {
        self.held.recv_timeout(WAIT).expect("no request arrived")
    }

    fn note(&self, method: &str) -> Value {
        let until = Instant::now() + WAIT;
        loop {
            let found = self
                .client
                .notes
                .lock()
                .unwrap()
                .iter()
                .find(|(m, _)| m == method)
                .map(|(_, p)| p.clone());
            if let Some(found) = found {
                return found;
            }
            assert!(Instant::now() < until, "{method} never arrived");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn count(&self, method: &str) -> usize {
        let notes = self.client.notes.lock().unwrap();
        notes.iter().filter(|(m, _)| m == method).count()
    }

    fn said(&self, text: &str) -> bool {
        self.client
            .notes
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _)| m == "session/update")
            .any(|(_, p)| p.to_string().contains(text))
    }
}

struct Home(std::path::PathBuf);

impl std::ops::Deref for Home {
    type Target = std::path::PathBuf;

    fn deref(&self) -> &std::path::PathBuf {
        &self.0
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn short_home() -> Home {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = notchling_engine::test_tmp::short_temp().join(format!(
        "nlsk-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    Home(dir)
}

struct Term {
    keys: Sender<Vec<u8>>,
    screen: Screen,
    done: Receiver<i32>,
    fake: Arc<ScriptedStream>,
    ctrl_c: Arc<std::sync::atomic::AtomicBool>,
    home: Home,
    folder: Temp,
}

impl Term {
    fn start() -> Term {
        Term::start_over(|fake| fake)
    }

    fn start_over(wrap: impl FnOnce(Arc<ScriptedStream>) -> Arc<dyn HttpStream>) -> Term {
        let fake = fake();
        fake.push(Ok(ScriptedAnswer::new(
            200,
            r#"{"data":[{"id":"q","max_model_len":8192},{"id":"q2","max_model_len":8192}]}"#,
        )));
        let (home, folder) = (short_home(), temp("sock-folder"));
        let (keys, rx) = channel();
        let screen = Screen::default();
        let (done_tx, done) = channel();
        let ctrl_c = cancel();
        let pressed = ctrl_c.clone();
        let (http, path, cwd, shown) = (
            wrap(fake.clone()),
            home.to_path_buf(),
            folder.to_path_buf(),
            screen.clone(),
        );
        std::thread::spawn(move || {
            let mut deps = Deps {
                env: Box::new(MapEnv::default()),
                http,
                cancel: pressed,
                default_home: path.clone(),
                retry: Some(vec![Duration::ZERO]),
                interactive: false,
                vault: None,
                terminal: Some((
                    Box::new(BufReader::new(Keys {
                        rx,
                        left: Vec::new(),
                    })),
                    Box::new(shown),
                )),
            };
            let args: Vec<String> = [
                &cwd.display().to_string(),
                "--base-url",
                "http://127.0.0.1:1/v1",
                "--model",
                "q",
                "--tools",
                "full",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect();
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                cli::run(&args, &mut deps, &mut out, &mut err)
            }));
            let _ = done_tx.send(ran.unwrap_or(101));
        });
        Term {
            keys,
            screen,
            done,
            fake,
            ctrl_c,
            home,
            folder,
        }
    }

    fn type_in(&self, text: &str) {
        self.keys.send(text.as_bytes().to_vec()).unwrap();
    }

    fn id(&self) -> String {
        let until = Instant::now() + WAIT;
        loop {
            let names: Vec<std::path::PathBuf> = std::fs::read_dir(self.home.join("run"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
            let listening = names
                .iter()
                .any(|p| p.extension().is_some_and(|x| x == "sock"));
            let found = names
                .iter()
                .find(|p| p.extension().is_some_and(|x| x == "lock"))
                .filter(|_| listening)
                .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()));
            if let Some(found) = found {
                return found;
            }
            assert!(
                Instant::now() < until,
                "the session never opened: {names:?} {}",
                self.screen.text()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn chat(&self) -> (String, Chat) {
        let id = self.id();
        let chat = Chat::attach(&self.home, &id);
        chat.open(&id);
        (id, chat)
    }

    fn screen_has(&self, text: &str) -> bool {
        let until = Instant::now() + WAIT;
        while Instant::now() < until {
            if self.screen.text().contains(text) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn leave(self) -> i32 {
        self.type_in("/exit\n");
        self.done.recv_timeout(WAIT).expect("the REPL never ended")
    }
}

fn write_call(term: &Term, call: &str, name: &str) {
    let target = term.folder.join(name);
    term.fake.push(Ok(tool_answer(
        call,
        "Write",
        &json!({"file_path": target.display().to_string(), "content": "x"}).to_string(),
    )));
}

fn selected(option: &str) -> Value {
    json!({"outcome": {"outcome": "selected", "optionId": option}})
}

fn gone(path: &Path) -> bool {
    let until = Instant::now() + WAIT;
    while Instant::now() < until {
        if !path.exists() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn chat_drives_a_prompt_while_the_terminal_waits() {
    let term = Term::start();
    term.fake.push(Ok(text_answer("pong")));
    let (id, chat) = term.chat();
    let done = chat
        .ask(
            "session/prompt",
            json!({"sessionId": id, "prompt": [{"type": "text", "text": "ping"}]}),
        )
        .unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    assert!(chat.said("pong"));
    assert!(term.screen_has("pong"), "{}", term.screen.text());
    assert_eq!(term.leave(), 0);
}

#[test]
fn the_socket_is_private_and_takes_one_client() {
    let term = Term::start();
    let (_, chat) = term.chat();
    let socket = std::fs::read_dir(term.home.join("run"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "sock"))
        .unwrap();
    let mode = std::fs::metadata(&socket).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "{mode:o}");
    assert!(connect(&term.home, &term.id()).is_none());
    chat.ask("initialize", json!({"protocolVersion": 1}))
        .unwrap();
    assert_eq!(term.leave(), 0);
}

#[test]
fn closing_chat_leaves_the_terminal_running_and_another_chat_can_attach() {
    let term = Term::start();
    let (id, chat) = term.chat();
    chat.conn.close();
    term.fake.push(Ok(text_answer("still here")));
    term.type_in("hello\n");
    assert!(term.screen_has("still here"), "{}", term.screen.text());
    let again = Chat::attach(&term.home, &id);
    again.open(&id);
    drop(again);
    assert_eq!(term.leave(), 0);
}

#[test]
fn the_socket_goes_away_when_the_session_ends() {
    let term = Term::start();
    let (_, _chat) = term.chat();
    let run = term.home.join("run");
    let socket = std::fs::read_dir(&run)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "sock"))
        .unwrap();
    assert_eq!(term.leave(), 0);
    assert!(gone(&socket));
}

#[test]
fn a_permission_answered_from_chat_runs_the_tool_and_hushes_the_terminal() {
    let term = Term::start();
    write_call(&term, "c1", "made.txt");
    term.fake.push(Ok(text_answer("done")));
    let (_, chat) = term.chat();
    term.type_in("write it\n");
    let (rpc, method, params) = chat.hold();
    assert_eq!(method, "session/request_permission");
    assert_eq!(params["toolCall"]["toolCallId"], "c1");
    chat.conn.respond(&rpc, selected("allow_once"));
    assert!(term.screen_has("Answered from Chat."));
    assert!(term.screen_has("done"), "{}", term.screen.text());
    assert!(term.folder.join("made.txt").exists());
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_permission_answered_at_the_terminal_withdraws_chats_card() {
    let term = Term::start();
    write_call(&term, "c1", "made.txt");
    term.fake.push(Ok(text_answer("done")));
    let (_, chat) = term.chat();
    term.type_in("write it\n");
    let (rpc, method, _) = chat.hold();
    assert_eq!(method, "session/request_permission");
    term.type_in("y\n");
    let withdrawn = chat.note("_notchling/prompt_withdrawn");
    assert_eq!(withdrawn["toolCallId"], "c1");
    assert!(term.screen_has("done"), "{}", term.screen.text());
    assert!(term.folder.join("made.txt").exists());
    chat.conn.respond(&rpc, selected("reject_once"));
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_message_queued_from_chat_runs_after_the_terminal_turn() {
    let term = Term::start();
    write_call(&term, "c1", "made.txt");
    term.fake.push(Ok(text_answer("first done")));
    term.fake.push(Ok(text_answer("second done")));
    let (id, chat) = term.chat();
    term.type_in("write it\n");
    let (rpc, _, _) = chat.hold();
    let queued = chat
        .ask(
            "_notchling/queue",
            json!({"sessionId": id, "text": "and then this"}),
        )
        .unwrap();
    assert_eq!(queued["duplicate"], false);
    chat.conn.respond(&rpc, selected("allow_once"));
    let ended = chat.note("_notchling/turn_end");
    assert_eq!(ended["sessionId"], id);
    assert!(term.screen_has("second done"), "{}", term.screen.text());
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_queued_message_can_be_taken_back_before_it_runs() {
    let term = Term::start();
    write_call(&term, "c1", "made.txt");
    term.fake.push(Ok(text_answer("first done")));
    let (id, chat) = term.chat();
    term.type_in("write it\n");
    let (rpc, _, _) = chat.hold();
    let queued = chat
        .ask(
            "_notchling/queue",
            json!({"sessionId": id, "text": "never mind"}),
        )
        .unwrap();
    let named = queued["id"].as_str().unwrap().to_string();
    let taken = chat
        .ask(
            "_notchling/take_back",
            json!({"sessionId": id, "id": named}),
        )
        .unwrap();
    assert_eq!(taken["taken"], true);
    chat.conn.respond(&rpc, selected("allow_once"));
    assert!(term.screen_has("first done"), "{}", term.screen.text());
    assert_eq!(term.fake.requests().len(), 3);
    assert_eq!(term.leave(), 0);
}

fn wait_for(path: &Path) {
    let until = Instant::now() + WAIT;
    while !path.exists() {
        assert!(Instant::now() < until, "{} never appeared", path.display());
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_terminal_line_while_chat_holds_the_turn_waits_its_turn() {
    let term = Term::start();
    term.fake.push(Ok(text_answer("from chat")));
    term.fake.push(Ok(text_answer("from terminal")));
    let (id, chat) = term.chat();
    let (started, go) = (term.folder.join("started"), term.folder.join("go"));
    term.type_in(&format!(
        "!touch {} && while [ ! -e {} ]; do sleep 0.02; done\n",
        started.display(),
        go.display()
    ));
    wait_for(&started);
    let prompted = chat.call(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "ping"}],
               "_meta": {"outbox": "o1"}}),
    );
    chat.note("_notchling/accepted");
    term.type_in("hello\n");
    std::fs::write(&go, "").unwrap();
    let done = prompted
        .recv_timeout(WAIT)
        .expect("chat never answered")
        .unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    assert!(term.screen_has("from terminal"), "{}", term.screen.text());
    let until = Instant::now() + WAIT;
    while !chat.said("from terminal") {
        assert!(Instant::now() < until, "chat never saw the terminal turn");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(chat.said("from chat"));
    assert_eq!(term.leave(), 0);
}

#[test]
fn chat_can_attach_while_the_terminal_is_in_a_turn() {
    let term = Term::start();
    write_call(&term, "c1", "made.txt");
    term.fake.push(Ok(text_answer("done")));
    let id = term.id();
    term.type_in("write it\n");
    assert!(term.screen_has("Write"), "{}", term.screen.text());
    let chat = Chat::attach(&term.home, &id);
    chat.open(&id);
    term.type_in("y\n");
    assert!(term.screen_has("done"), "{}", term.screen.text());
    assert_eq!(term.leave(), 0);
}

#[test]
fn ctrl_c_at_the_terminal_stops_a_turn_from_chat() {
    let term = Term::start();
    let never = term.folder.join("never");
    term.fake.push(Ok(tool_answer(
        "b1",
        "Bash",
        &json!({"command": format!("while [ ! -e {} ]; do sleep 0.05; done", never.display())})
            .to_string(),
    )));
    term.fake.push(Ok(text_answer("stopped")));
    let (id, chat) = term.chat();
    let prompted = chat.call(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "wait"}]}),
    );
    let (rpc, method, _) = chat.hold();
    assert_eq!(method, "session/request_permission");
    chat.conn.respond(&rpc, selected("allow_once"));
    term.ctrl_c.store(true, std::sync::atomic::Ordering::SeqCst);
    let done = prompted.recv_timeout(WAIT).expect("the turn never stopped");
    let _ = std::fs::write(&never, "");
    assert_eq!(done.unwrap()["stopReason"], "cancelled");
    assert!(!term.screen.text().contains("Press Ctrl-C again"));
    assert_eq!(term.leave(), 0);
}

#[test]
fn chat_that_comes_back_mid_turn_sees_the_turn_end() {
    let term = Term::start();
    let go = term.folder.join("go");
    term.fake.push(Ok(tool_answer(
        "b1",
        "Bash",
        &json!({"command": format!("while [ ! -e {} ]; do sleep 0.05; done", go.display())})
            .to_string(),
    )));
    term.fake.push(Ok(text_answer("all done")));
    let (id, chat) = term.chat();
    let _prompted = chat.call(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "wait"}]}),
    );
    let (rpc, _, _) = chat.hold();
    chat.conn.respond(&rpc, selected("allow_once"));
    chat.conn.close();
    let again = Chat::attach(&term.home, &id);
    again.open(&id);
    again.note("_notchling/turn_start");
    std::fs::write(&go, "").unwrap();
    let ended = again.note("_notchling/turn_end");
    assert_eq!(ended["stopReason"], "end_turn");
    assert!(term.screen_has("all done"), "{}", term.screen.text());
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_mode_changed_at_the_terminal_reaches_chat() {
    let term = Term::start();
    let (_, chat) = term.chat();
    term.type_in("/mode plan\n");
    let until = Instant::now() + WAIT;
    while !chat.said("config_option_update") {
        assert!(Instant::now() < until, "chat never heard of the new mode");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(chat.said("\"currentValue\":\"plan\""));
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_chat_that_loads_after_the_turn_began_hears_one_turn_start() {
    let term = Term::start();
    write_call(&term, "c1", "made.txt");
    term.fake.push(Ok(text_answer("done")));
    let id = term.id();
    let chat = Chat::attach(&term.home, &id);
    term.type_in("write it\n");
    assert!(term.screen_has("Write"), "{}", term.screen.text());
    chat.open(&id);
    term.type_in("y\n");
    let ended = chat.note("_notchling/turn_end");
    assert_eq!(ended["stopReason"], "end_turn");
    assert_eq!(chat.count("_notchling/turn_start"), 1);
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_chat_turn_that_shows_nothing_leaves_one_prompt() {
    let term = Term::start();
    term.fake.push(Ok(ScriptedAnswer::new(
        400,
        r#"{"error":{"message":"no"}}"#,
    )));
    let (id, chat) = term.chat();
    let done = chat.ask(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "hello"}]}),
    );
    assert!(done.is_err(), "{done:?}");
    term.type_in("/todos\n");
    assert!(term.screen_has("No todos."), "{}", term.screen.text());
    assert!(
        !term.screen.text().contains("> > "),
        "{:?}",
        term.screen.text()
    );
    assert_eq!(term.leave(), 0);
}

#[test]
fn chat_is_offered_the_endpoints_models_and_no_other() {
    let term = Term::start();
    let id = term.id();
    let chat = Chat::attach(&term.home, &id);
    chat.ask("initialize", json!({"protocolVersion": 1}))
        .unwrap();
    let loaded = chat
        .ask(
            "session/load",
            json!({"sessionId": id, "cwd": "/", "mcpServers": []}),
        )
        .unwrap();
    assert!(loaded.to_string().contains("\"q2\""), "{loaded}");
    let pick = |value: &str| {
        chat.ask(
            "session/set_config_option",
            json!({"sessionId": id, "configId": "model", "value": value}),
        )
    };
    assert!(pick("nope").is_err());
    assert!(pick("q2").is_ok());
    assert_eq!(term.leave(), 0);
}

#[test]
fn a_cancel_from_chat_stops_a_terminal_turn_that_waits_for_an_answer() {
    let term = Term::start();
    write_call(&term, "c1", "made.txt");
    term.fake.push(Ok(text_answer("done")));
    let (id, chat) = term.chat();
    term.type_in("write it\n");
    let (_, method, _) = chat.hold();
    assert_eq!(method, "session/request_permission");
    chat.conn.notify("session/cancel", json!({"sessionId": id}));
    assert!(term.screen_has("Interrupted."), "{}", term.screen.text());
    assert!(!term.screen.text().contains("Press Ctrl-C again"));
    assert!(!term.folder.join("made.txt").exists());
    assert_eq!(term.leave(), 0);
}

#[path = "terminal_socket/compact.rs"]
mod compact;
