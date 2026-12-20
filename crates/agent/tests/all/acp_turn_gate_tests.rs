#![cfg(unix)]
use crate::common;

use common::*;
use notchling_agent::acp;
use notchling_agent::cli::{self, Deps};
use notchling_agent::secrets::MapEnv;
use notchling_engine::providers::http_stream::{ScriptedAnswer, ScriptedStream};
use notchling_engine::tools::acp::pipe;
use notchling_engine::tools::acp::{Connection, Handler};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);
const GATE: &str = "_notchling/gate";

struct Client {
    conn: OnceLock<Connection>,
    scripted: Mutex<HashMap<String, VecDeque<Value>>>,
    seen: Mutex<Vec<(String, Value)>>,
}

impl Handler for Client {
    fn notification(&self, _method: &str, _params: &Value) {}

    fn request(&self, id: &Value, method: &str, params: &Value) {
        self.seen
            .lock()
            .unwrap()
            .push((method.to_string(), params.clone()));
        let next = self
            .scripted
            .lock()
            .unwrap()
            .get_mut(method)
            .and_then(VecDeque::pop_front);
        if let Some(result) = next {
            self.conn.get().unwrap().respond(id, result);
        }
    }

    fn exit(&self, _message: Option<String>) {}
}

struct Rig {
    conn: Connection,
    client: Arc<Client>,
    done: Receiver<i32>,
    fake: Arc<ScriptedStream>,
    _home: Temp,
    folder: Temp,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.conn.close();
        let _ = self.done.recv_timeout(WAIT);
    }
}

fn start() -> Rig {
    let fake = fake();
    fake.push(Ok(ScriptedAnswer::new(
        200,
        r#"{"data":[{"id":"q","max_model_len":100000}]}"#,
    )));
    let (home, folder) = (temp("gate-home"), temp("gate-folder"));
    let (server, client_end) = pipe::pair();
    let (done_tx, done) = channel();
    let (path, http) = (home.to_path_buf(), fake.clone());
    std::thread::spawn(move || {
        let mut deps = Deps {
            env: Box::new(MapEnv::default()),
            http,
            cancel: cancel(),
            default_home: path.clone(),
            retry: Some(vec![Duration::ZERO]),
            terminal: None,
            interactive: false,
            vault: None,
        };
        let args = [
            "acp",
            "--home",
            &path.display().to_string(),
            "--base-url",
            "http://127.0.0.1:8000/v1",
            "--allow-http",
        ]
        .map(String::from);
        let parsed = cli::parse(&args).unwrap();
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            acp::serve(&mut deps, &parsed, None, server.reader, server.writer)
        }));
        let _ = done_tx.send(ran.unwrap_or(101));
    });
    let client = Arc::new(Client {
        conn: OnceLock::new(),
        scripted: Mutex::new(HashMap::new()),
        seen: Mutex::new(Vec::new()),
    });
    let conn = Connection::over(client_end.reader, client_end.writer, "agent");
    client.conn.set(conn.clone()).ok();
    conn.start(client.clone());
    Rig {
        conn,
        client,
        done,
        fake,
        _home: home,
        folder,
    }
}

impl Rig {
    fn script(&self, method: &str, answers: &[Value]) {
        self.client
            .scripted
            .lock()
            .unwrap()
            .insert(method.to_string(), answers.iter().cloned().collect());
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

    fn begin(&self, meta: Value) -> String {
        self.ask("initialize", json!({"protocolVersion": 1}))
            .unwrap();
        let folder = self.folder.canonicalize().unwrap().display().to_string();
        let made = self
            .ask(
                "session/new",
                json!({"cwd": folder, "mcpServers": [], "_meta": meta}),
            )
            .unwrap();
        made["sessionId"].as_str().unwrap().to_string()
    }

    fn turn(&self, id: &str, text: &str) -> Value {
        self.call(
            "session/prompt",
            json!({"sessionId": id, "prompt": [{"type": "text", "text": text}]}),
        )
        .recv_timeout(WAIT)
        .expect("the turn never ended")
        .unwrap()
    }

    fn requests(&self, method: &str) -> Vec<Value> {
        self.client
            .seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _)| m == method)
            .map(|(_, p)| p.clone())
            .collect()
    }

    fn completions(&self) -> Vec<String> {
        self.fake
            .requests()
            .iter()
            .filter(|r| r.url.ends_with("/chat/completions"))
            .map(|r| String::from_utf8_lossy(r.body.as_deref().unwrap_or_default()).into_owned())
            .collect()
    }
}

#[test]
fn a_session_without_the_turn_gate_flag_ends_its_turn_without_asking_the_gate() {
    let rig = start();
    rig.fake.push(Ok(text_answer("done")));
    let id = rig.begin(json!({"model": "q", "context": 5000000, "mode": "ask"}));
    let done = rig.turn(&id, "hello");
    assert_eq!(done["stopReason"], "end_turn");
    assert!(rig.requests(GATE).is_empty());
    assert_eq!(rig.completions().len(), 1);
}

#[test]
fn with_the_turn_gate_flag_a_failing_gate_adds_one_more_turn() {
    let rig = start();
    rig.script(
        GATE,
        &[
            json!({"verdict": "fail", "feedback": "tests fail", "attempt": 1, "max": 2}),
            json!({"verdict": "pass"}),
        ],
    );
    rig.fake.push(Ok(text_answer("first")));
    rig.fake.push(Ok(text_answer("second")));
    let id = rig.begin(json!({"model": "q", "context": 5000000, "mode": "ask", "turnGate": true}));
    let done = rig.turn(&id, "hello");
    assert_eq!(done["stopReason"], "end_turn");
    let asked = rig.requests(GATE);
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0]["provider"], "notchling");
    assert_eq!(asked[0]["session"], id);
    assert_eq!(asked[1]["retry"], true);
    let completions = rig.completions();
    assert_eq!(completions.len(), 2);
    assert!(completions[1].contains("tests fail"));
}
