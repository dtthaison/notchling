#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::acp;
use notchling_agent::cli::{self, Deps};
use notchling_agent::lease::Lease;
use notchling_agent::secrets::MapEnv;
use notchling_engine::providers::http_stream::{
    HttpStream, ScriptedAnswer, ScriptedStream, StreamRequest, StreamResponse,
};
use notchling_engine::tools::acp::pipe;
use notchling_engine::tools::acp::{Connection, Handler};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(20);

struct Gate {
    inner: Arc<ScriptedStream>,
    held: AtomicBool,
    hold_models: AtomicBool,
    panic_chat: AtomicBool,
    panic_models: AtomicBool,
    entered: Mutex<Sender<()>>,
}

impl HttpStream for Gate {
    fn open(
        &self,
        request: &StreamRequest,
        cancel: Arc<AtomicBool>,
    ) -> Result<StreamResponse, String> {
        let chat = request.url.ends_with("/chat/completions");
        let models = request.url.ends_with("/models");
        let wait = (chat && self.held.load(Ordering::SeqCst))
            || (models && self.hold_models.load(Ordering::SeqCst));
        if wait {
            let _ = self.entered.lock().unwrap().send(());
            let until = Instant::now() + WAIT;
            while self.held.load(Ordering::SeqCst) || self.hold_models.load(Ordering::SeqCst) {
                if cancel.load(Ordering::SeqCst) {
                    return Err("cancelled".into());
                }
                if Instant::now() > until {
                    return Err("the test never let the request go".into());
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        if models && self.panic_models.load(Ordering::SeqCst) {
            panic!("the test made the model list panic");
        }
        if chat && self.panic_chat.load(Ordering::SeqCst) {
            panic!("the test made the model request panic");
        }
        self.inner.open(request, cancel)
    }
}

#[derive(Default)]
struct Heard {
    notes: Mutex<Vec<(String, Value)>>,
    ended: AtomicBool,
}

impl Handler for Heard {
    fn notification(&self, method: &str, params: &Value) {
        self.notes
            .lock()
            .unwrap()
            .push((method.to_string(), params.clone()));
    }

    fn request(&self, _id: &Value, _method: &str, _params: &Value) {}

    fn exit(&self, _message: Option<String>) {
        self.ended.store(true, Ordering::SeqCst);
    }
}

struct Server {
    client: Connection,
    done: Receiver<i32>,
    code: Option<i32>,
}

impl Server {
    fn wait(&mut self) -> i32 {
        if self.code.is_none() {
            self.code = Some(
                self.done
                    .recv_timeout(WAIT)
                    .expect("the server never ended"),
            );
        }
        self.code.unwrap()
    }

    fn finish(&mut self) -> i32 {
        self.client.close();
        self.wait()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.code.is_none() {
            self.client.close();
            let _ = self.done.recv_timeout(WAIT);
        }
    }
}

struct Rig {
    client: Connection,
    server: Server,
    heard: Arc<Heard>,
    fake: Arc<ScriptedStream>,
    gate: Arc<Gate>,
    entered: Receiver<()>,
    signal: Arc<AtomicBool>,
    home: Temp,
    folder: Temp,
}

fn args(home: &Path, extra: &[&str]) -> Vec<String> {
    let mut list: Vec<String> = [
        "acp",
        "--home",
        &home.display().to_string(),
        "--base-url",
        "http://127.0.0.1:8000/v1",
        "--allow-http",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    list.extend(extra.iter().map(|s| s.to_string()));
    list
}

fn models() -> ScriptedAnswer {
    ScriptedAnswer::new(
        200,
        r#"{"data":[{"id":"q","max_model_len":8192},{"id":"other"}]}"#,
    )
}

fn start(fake: Arc<ScriptedStream>, home: Temp, folder: Temp) -> Rig {
    start_over(fake, home, folder, |writer| writer)
}

fn start_over<W: std::io::Write + Send + 'static>(
    fake: Arc<ScriptedStream>,
    home: Temp,
    folder: Temp,
    wrap: impl FnOnce(pipe::PipeWriter) -> W + Send + 'static,
) -> Rig {
    let (entered_tx, entered) = channel();
    let gate = Arc::new(Gate {
        inner: fake.clone(),
        held: AtomicBool::new(false),
        hold_models: AtomicBool::new(false),
        panic_chat: AtomicBool::new(false),
        panic_models: AtomicBool::new(false),
        entered: Mutex::new(entered_tx),
    });
    let (server, client_end) = pipe::pair();
    let (done_tx, done) = channel();
    let (path, http) = (home.to_path_buf(), gate.clone());
    let signal = cancel();
    let wired = signal.clone();
    std::thread::spawn(move || {
        let mut deps = Deps {
            env: Box::new(MapEnv::default()),
            http,
            cancel: wired,
            default_home: path.clone(),
            retry: Some(vec![Duration::ZERO]),
            terminal: None,
            interactive: false,
            vault: None,
        };
        let parsed = cli::parse(&args(&path, &[])).unwrap();
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            acp::serve(&mut deps, &parsed, None, server.reader, wrap(server.writer))
        }));
        let _ = done_tx.send(ran.unwrap_or(101));
    });
    let heard = Arc::new(Heard::default());
    let client = Connection::over(client_end.reader, client_end.writer, "agent");
    client.start(heard.clone());
    Rig {
        server: Server {
            client: client.clone(),
            done,
            code: None,
        },
        client,
        heard,
        fake,
        gate,
        entered,
        signal,
        home,
        folder,
    }
}

fn rig() -> Rig {
    let fake = fake();
    fake.push(Ok(models()));
    start(fake, temp("acp-home"), temp("acp-folder"))
}

impl Rig {
    fn ask(&self, method: &str, params: Value) -> Result<Value, String> {
        let (tx, rx) = channel();
        self.client.request(
            method,
            params,
            Box::new(move |result| {
                let _ = tx.send(result);
            }),
        );
        rx.recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("{method} never answered"))
    }

    fn begin(&self, meta: Value) -> String {
        self.ask("initialize", json!({"protocolVersion": 1}))
            .unwrap();
        let mut full = json!({"model": "q", "context": 8192});
        for (key, value) in meta.as_object().unwrap() {
            full[key] = value.clone();
        }
        let made = self
            .ask(
                "session/new",
                json!({"cwd": self.folder.display().to_string(), "mcpServers": [], "_meta": full}),
            )
            .unwrap();
        made["sessionId"].as_str().unwrap().to_string()
    }

    fn prompt(&self, id: &str, text: &str, outbox: Option<&str>) -> Result<Value, String> {
        let mut params = json!({"sessionId": id, "prompt": [{"type": "text", "text": text}]});
        if let Some(outbox) = outbox {
            params["_meta"] = json!({"outbox": outbox});
        }
        self.ask("session/prompt", params)
    }

    fn notes(&self, method: &str) -> Vec<Value> {
        self.heard
            .notes
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _)| m == method)
            .map(|(_, p)| p.clone())
            .collect()
    }

    fn updates(&self, kind: &str) -> Vec<Value> {
        self.notes("session/update")
            .into_iter()
            .map(|p| p["update"].clone())
            .filter(|u| u["sessionUpdate"] == kind)
            .collect()
    }

    fn hold(&self) {
        self.gate.held.store(true, Ordering::SeqCst);
    }

    fn release(&self) {
        self.gate.held.store(false, Ordering::SeqCst);
    }

    fn wait_inside(&self) {
        self.entered
            .recv_timeout(WAIT)
            .expect("a model request never started");
    }

    fn chat_bodies(&self) -> Vec<Value> {
        self.fake
            .requests()
            .iter()
            .filter(|r| r.url.ends_with("/chat/completions"))
            .map(|r| serde_json::from_slice(r.body.as_ref().unwrap()).unwrap())
            .collect()
    }

    fn lines(&self, id: &str) -> Vec<Value> {
        let mut found = Vec::new();
        collect(&self.home.join("sessions"), id, &mut found);
        found
    }

    fn close(self) -> (i32, Temp, Temp, Arc<ScriptedStream>) {
        let Rig {
            mut server,
            home,
            folder,
            fake,
            ..
        } = self;
        let code = server.finish();
        (code, home, folder, fake)
    }
}

fn collect(dir: &Path, id: &str, found: &mut Vec<Value>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path: PathBuf = entry.path();
        if path.is_dir() {
            collect(&path, id, found);
        } else if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(id))
        {
            for line in std::fs::read_to_string(&path).unwrap().lines() {
                found.push(serde_json::from_str(line).unwrap());
            }
        }
    }
}

fn kinds(lines: &[Value]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l["t"].as_str().unwrap().to_string())
        .collect()
}

fn text_of_message(message: &Value) -> String {
    message["content"].as_str().unwrap_or_default().to_string()
}

#[test]
fn initialize_new_and_prompt_stream_to_end_turn() {
    let rig = rig();
    rig.fake.push(Ok(text_answer("hello there")));
    let init = rig
        .ask("initialize", json!({"protocolVersion": 1}))
        .unwrap();
    assert_eq!(init["protocolVersion"], 1);
    assert_eq!(init["agentCapabilities"]["loadSession"], true);
    let id = rig.begin(json!({}));
    let done = rig.prompt(&id, "hi", None).unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    assert_eq!(done["usage"]["inputTokens"], 10);
    let chunks: String = rig
        .updates("agent_message_chunk")
        .iter()
        .map(|u| u["content"]["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(chunks, "hello there");
    let usage = rig.updates("usage_update");
    assert_eq!(usage.len(), 1);
    assert_eq!(usage[0]["size"], 8192);
    let lines = rig.lines(&id);
    let kinds = kinds(&lines);
    assert_eq!(kinds.first().map(String::as_str), Some("meta"));
    assert!(kinds.contains(&"turn_start".to_string()));
    assert_eq!(kinds.last().map(String::as_str), Some("turn_end"));
    assert_eq!(lines[0]["model"], "q");
    assert_eq!(lines[0]["mode"], "ask");
    assert_eq!(
        rig.chat_bodies()[0]
            .to_string()
            .contains("Commands run in a sandbox"),
        lines[0]["sandbox"] == "seatbelt"
    );
}

#[test]
fn a_tool_call_is_streamed_and_a_write_in_plan_mode_is_refused() {
    let rig = rig();
    let target = rig.folder.join("made.txt");
    rig.fake.push(Ok(tool_answer(
        "c1",
        "Write",
        &json!({"file_path": target.display().to_string(), "content": "x"}).to_string(),
    )));
    rig.fake.push(Ok(text_answer("could not")));
    let id = rig.begin(json!({"mode": "plan"}));
    let done = rig.prompt(&id, "write it", None).unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    let calls = rig.updates("tool_call");
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["toolCallId"], "c1");
    assert_eq!(calls[0]["kind"], "edit");
    let results = rig.updates("tool_call_update");
    assert_eq!(results[0]["status"], "failed");
    assert!(!target.exists());
}

#[test]
fn new_without_a_model_is_refused_and_a_prompt_before_new_too() {
    let rig = rig();
    rig.ask("initialize", json!({})).unwrap();
    let early = rig.prompt("x", "hi", None).unwrap_err();
    assert!(early.contains("session/new"), "{early}");
    let none = rig
        .ask(
            "session/new",
            json!({"cwd": rig.folder.display().to_string()}),
        )
        .unwrap_err();
    assert!(none.contains("model"), "{none}");
    let relative = rig
        .ask(
            "session/new",
            json!({"cwd": "here", "_meta": {"model": "q"}}),
        )
        .unwrap_err();
    assert!(relative.contains("absolute"), "{relative}");
}

#[test]
fn cancel_mid_turn_ends_with_cancelled() {
    let rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let (tx, rx) = channel();
    rig.client.request(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "long"}]}),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    rig.wait_inside();
    rig.client
        .notify("session/cancel", json!({"sessionId": id}));
    let done = rx.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(done["stopReason"], "cancelled");
    let lines = rig.lines(&id);
    assert_eq!(lines.last().unwrap()["reason"], "interrupted");
    rig.release();
    rig.fake.push(Ok(text_answer("again")));
    let again = rig.prompt(&id, "go on", None).unwrap();
    assert_eq!(again["stopReason"], "end_turn");
}

#[test]
fn a_prompt_during_a_turn_is_refused() {
    let rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let (tx, rx) = channel();
    rig.client.request(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "one"}]}),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    rig.wait_inside();
    let second = rig.prompt(&id, "two", None).unwrap_err();
    assert!(second.contains("queue"), "{second}");
    rig.fake.push(Ok(text_answer("done")));
    rig.release();
    assert_eq!(
        rx.recv_timeout(WAIT).unwrap().unwrap()["stopReason"],
        "end_turn"
    );
}

#[test]
fn set_config_option_writes_config_and_the_next_request_uses_it() {
    let rig = rig();
    let id = rig.begin(json!({}));
    let set = rig
        .ask(
            "session/set_config_option",
            json!({"sessionId": id, "configId": "model", "value": "other"}),
        )
        .unwrap();
    let options = set["configOptions"].as_array().unwrap();
    let model = options.iter().find(|o| o["id"] == "model").unwrap();
    assert_eq!(model["currentValue"], "other");
    let mode = rig
        .ask(
            "session/set_config_option",
            json!({"sessionId": id, "configId": "mode", "value": "plan"}),
        )
        .unwrap();
    let current = mode["configOptions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == "mode")
        .unwrap()["currentValue"]
        .clone();
    assert_eq!(current, "plan");
    rig.ask(
        "session/set_config_option",
        json!({"sessionId": id, "configId": "effort", "value": "high"}),
    )
    .unwrap();
    for (option, value) in [("model", "nope"), ("mode", "full"), ("size", "x")] {
        let error = rig
            .ask(
                "session/set_config_option",
                json!({"sessionId": id, "configId": option, "value": value}),
            )
            .unwrap_err();
        assert!(!error.is_empty());
    }
    let config: Vec<Value> = rig
        .lines(&id)
        .into_iter()
        .filter(|l| l["t"] == "config")
        .collect();
    assert_eq!(config.len(), 3);
    assert_eq!(config[0]["model"], "other");
    assert_eq!(config[1]["mode"], "plan");
    assert_eq!(config[2]["effort"], "high");
    rig.fake.push(Ok(text_answer("ok")));
    rig.prompt(&id, "hi", None).unwrap();
    assert_eq!(rig.chat_bodies()[0]["model"], "other");
}

#[test]
fn a_queued_message_runs_after_the_turn() {
    let rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let (tx, rx) = channel();
    rig.client.request(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "first"}]}),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    rig.wait_inside();
    let queued = rig
        .ask(
            "_notchling/queue",
            json!({"sessionId": id, "text": "second", "outbox": "ob-2"}),
        )
        .unwrap();
    assert_eq!(queued["duplicate"], false);
    let again = rig
        .ask(
            "_notchling/queue",
            json!({"sessionId": id, "text": "second", "outbox": "ob-2"}),
        )
        .unwrap();
    assert_eq!(again["duplicate"], true);
    assert_eq!(again["id"], queued["id"]);
    rig.fake.push(Ok(text_answer("one")));
    rig.fake.push(Ok(text_answer("two")));
    rig.release();
    assert_eq!(
        rx.recv_timeout(WAIT).unwrap().unwrap()["stopReason"],
        "end_turn"
    );
    let until = Instant::now() + WAIT;
    while rig.notes("_notchling/turn_end").is_empty() {
        assert!(Instant::now() < until, "the queued turn never ended");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        rig.notes("_notchling/turn_end")[0]["stopReason"],
        "end_turn"
    );
    let lines = rig.lines(&id);
    let starts = lines.iter().filter(|l| l["t"] == "turn_start").count();
    assert_eq!(starts, 2);
    let user = lines
        .iter()
        .find(|l| l["t"] == "user" && l["text"] == "second")
        .unwrap();
    assert_eq!(user["outbox"], "ob-2");
    assert_eq!(user["id"], queued["id"]);
    let late = rig
        .ask(
            "_notchling/take_back",
            json!({"sessionId": id, "id": queued["id"]}),
        )
        .unwrap();
    assert_eq!(late["taken"], false);
    let by_outbox = rig
        .ask(
            "_notchling/take_back",
            json!({"sessionId": id, "outbox": "ob-2"}),
        )
        .unwrap();
    assert_eq!(by_outbox["taken"], false);
    assert_eq!(
        by_outbox["seen"], true,
        "a message the turn took stays seen"
    );
    let never = rig
        .ask(
            "_notchling/take_back",
            json!({"sessionId": id, "outbox": "ob-never"}),
        )
        .unwrap();
    assert_eq!(never, json!({"taken": false, "seen": false}));
}

#[test]
fn a_steer_lands_in_the_same_turn_after_the_tool_result() {
    let rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let (tx, rx) = channel();
    rig.fake.push(Ok(tool_answer(
        "c1",
        "Glob",
        &json!({"pattern": "*.nothing", "path": null}).to_string(),
    )));
    rig.fake.push(Ok(text_answer("seen")));
    rig.client.request(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "look"}]}),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    rig.wait_inside();
    rig.ask(
        "_notchling/steer",
        json!({"sessionId": id, "text": "use the other folder"}),
    )
    .unwrap();
    rig.release();
    assert_eq!(
        rx.recv_timeout(WAIT).unwrap().unwrap()["stopReason"],
        "end_turn"
    );
    let bodies = rig.chat_bodies();
    assert_eq!(bodies.len(), 2);
    let second: Vec<String> = bodies[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(text_of_message)
        .collect();
    assert!(
        second.iter().any(|m| m == "use the other folder"),
        "{second:?}"
    );
    let lines = rig.lines(&id);
    assert_eq!(lines.iter().filter(|l| l["t"] == "turn_start").count(), 1);
}

#[test]
fn take_back_before_delivery_never_reaches_the_model() {
    let rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    let (tx, rx) = channel();
    rig.client.request(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "first"}]}),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    );
    rig.wait_inside();
    let queued = rig
        .ask(
            "_notchling/queue",
            json!({"sessionId": id, "text": "never", "outbox": "ob-9"}),
        )
        .unwrap();
    let taken = rig
        .ask(
            "_notchling/take_back",
            json!({"sessionId": id, "id": queued["id"]}),
        )
        .unwrap();
    assert_eq!(taken["taken"], true);
    let by_outbox = rig
        .ask(
            "_notchling/take_back",
            json!({"sessionId": id, "outbox": "ob-9"}),
        )
        .unwrap();
    assert_eq!(by_outbox["taken"], false);
    assert_eq!(
        by_outbox["seen"], false,
        "a message taken back is forgotten"
    );
    rig.fake.push(Ok(text_answer("one")));
    rig.release();
    assert_eq!(
        rx.recv_timeout(WAIT).unwrap().unwrap()["stopReason"],
        "end_turn"
    );
    assert_eq!(rig.chat_bodies().len(), 1);
    let lines = rig.lines(&id);
    let dropped = lines.iter().find(|l| l["t"] == "dropped").unwrap();
    assert_eq!(dropped["reason"], "taken_back");
    let resent = rig
        .ask(
            "_notchling/queue",
            json!({"sessionId": id, "text": "now", "outbox": "ob-9"}),
        )
        .unwrap();
    assert_eq!(resent["duplicate"], false);
}

#[test]
fn a_prompt_with_a_known_outbox_id_is_acknowledged_and_not_run_again() {
    let rig = rig();
    rig.fake.push(Ok(text_answer("once")));
    let id = rig.begin(json!({}));
    let first = rig.prompt(&id, "hello", Some("ob-1")).unwrap();
    assert!(first["_meta"].is_null());
    let second = rig.prompt(&id, "hello", Some("ob-1")).unwrap();
    assert_eq!(second["stopReason"], "end_turn");
    assert_eq!(second["_meta"]["duplicate"], true);
    assert_eq!(rig.chat_bodies().len(), 1);
    let users = rig
        .lines(&id)
        .into_iter()
        .filter(|l| l["t"] == "user")
        .count();
    assert_eq!(users, 1);
}

#[test]
fn load_resumes_with_history_and_remembers_outbox_ids() {
    let rig = rig();
    rig.fake.push(Ok(text_answer("first answer")));
    let id = rig.begin(json!({}));
    rig.prompt(&id, "remember me", Some("ob-1")).unwrap();
    let (code, home, folder, _) = rig.close();
    assert_eq!(code, 0);
    let fake = fake();
    fake.push(Ok(models()));
    let rig = start(fake, home, folder);
    rig.ask("initialize", json!({})).unwrap();
    let loaded = rig
        .ask(
            "session/load",
            json!({"sessionId": id, "cwd": rig.folder.display().to_string(), "mcpServers": []}),
        )
        .unwrap();
    assert!(loaded["configOptions"].is_array());
    let users = rig.updates("user_message_chunk");
    assert_eq!(users[0]["content"]["text"], "remember me");
    let said = rig.updates("agent_message_chunk");
    assert_eq!(said[0]["content"]["text"], "first answer");
    let duplicate = rig.prompt(&id, "remember me", Some("ob-1")).unwrap();
    assert_eq!(duplicate["_meta"]["duplicate"], true);
    rig.fake.push(Ok(text_answer("second answer")));
    rig.prompt(&id, "and now", None).unwrap();
    let body = &rig.chat_bodies()[0];
    let messages: Vec<String> = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(text_of_message)
        .collect();
    assert!(messages.iter().any(|m| m.contains("remember me")));
    assert!(messages.iter().any(|m| m == "first answer"));
    let lines = rig.lines(&id);
    assert_eq!(lines.iter().filter(|l| l["t"] == "meta").count(), 1);
}

#[test]
fn load_of_an_unknown_session_is_refused() {
    let rig = rig();
    rig.ask("initialize", json!({})).unwrap();
    let error = rig
        .ask("session/load", json!({"sessionId": "nope", "cwd": "/tmp"}))
        .unwrap_err();
    assert!(error.contains("No session"), "{error}");
    let fresh = rig.begin(json!({}));
    assert!(!fresh.is_empty());
}

#[test]
fn eof_ends_the_turn_and_releases_the_lease() {
    let rig = rig();
    rig.hold();
    let id = rig.begin(json!({}));
    assert!(Lease::acquire(&rig.home, &id).is_none());
    rig.client.request(
        "session/prompt",
        json!({"sessionId": id, "prompt": [{"type": "text", "text": "long"}]}),
        Box::new(|_| {}),
    );
    rig.wait_inside();
    let queued = rig
        .ask(
            "_notchling/queue",
            json!({"sessionId": id, "text": "later"}),
        )
        .unwrap();
    assert!(queued["id"].is_string());
    let (code, home, _folder, _) = rig.close();
    assert_eq!(code, 0);
    assert!(lease_freed(&home, &id));
    let mut lines = Vec::new();
    collect(&home.join("sessions"), &id, &mut lines);
    let ends: Vec<&Value> = lines.iter().filter(|l| l["t"] == "turn_end").collect();
    assert_eq!(ends.len(), 1);
    assert_eq!(ends[0]["reason"], "interrupted");
    let dropped = lines.iter().find(|l| l["t"] == "dropped").unwrap();
    assert_eq!(dropped["reason"], "session_closed");
}

#[test]
fn the_acp_command_parses_and_takes_no_folder() {
    let parsed = cli::parse(&args(Path::new("/tmp/h"), &["--no-sandbox"])).unwrap();
    assert_eq!(parsed.command, cli::Command::Acp);
    assert!(parsed.no_sandbox);
    assert!(cli::parse(&["acp".to_string(), "/tmp".to_string()]).is_err());
}

fn await_lease(home: &Path, id: &str) -> Option<Lease> {
    let until = Instant::now() + WAIT;
    while Instant::now() < until {
        if let Some(lease) = Lease::acquire(home, id) {
            return Some(lease);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

fn lease_freed(home: &Path, id: &str) -> bool {
    await_lease(home, id).is_some()
}

#[path = "acp_server/more.rs"]
mod more;

#[path = "acp_server/jam.rs"]
mod jam;

#[path = "acp_server/compact.rs"]
mod compact;
