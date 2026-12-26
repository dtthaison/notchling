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
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);

struct Client {
    conn: OnceLock<Connection>,
    scripted: Mutex<HashMap<String, VecDeque<Value>>>,
    seen: Mutex<Vec<(String, Value)>>,
    notes: Mutex<Vec<(String, Value)>>,
    arrived: Mutex<Sender<(Value, String)>>,
    cancel_first: AtomicBool,
    failing: Mutex<HashSet<String>>,
}

impl Handler for Client {
    fn notification(&self, method: &str, params: &Value) {
        self.notes
            .lock()
            .unwrap()
            .push((method.to_string(), params.clone()));
    }

    fn request(&self, id: &Value, method: &str, params: &Value) {
        self.seen
            .lock()
            .unwrap()
            .push((method.to_string(), params.clone()));
        if self.failing.lock().unwrap().contains(method) {
            self.conn
                .get()
                .unwrap()
                .respond_error(id, -32601, "Not supported");
            return;
        }
        if self.cancel_first.load(Ordering::SeqCst) {
            let session = params["sessionId"].clone();
            self.conn
                .get()
                .unwrap()
                .notify("session/cancel", json!({"sessionId": session}));
        }
        let next = self
            .scripted
            .lock()
            .unwrap()
            .get_mut(method)
            .and_then(VecDeque::pop_front);
        match next {
            Some(result) => self.conn.get().unwrap().respond(id, result),
            None => {
                let _ = self
                    .arrived
                    .lock()
                    .unwrap()
                    .send((id.clone(), method.to_string()));
            }
        }
    }

    fn exit(&self, _message: Option<String>) {}
}

struct Rig {
    conn: Connection,
    client: Arc<Client>,
    held: Receiver<(Value, String)>,
    done: Receiver<i32>,
    fake: Arc<ScriptedStream>,
    home: Temp,
    folder: Temp,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.conn.close();
        let _ = self.done.recv_timeout(WAIT);
    }
}

fn selected(option: &str) -> Value {
    json!({"outcome": {"outcome": "selected", "optionId": option}})
}

fn start(env: &[(&str, &str)], mcp: bool) -> Rig {
    let fake = fake();
    fake.push(Ok(ScriptedAnswer::new(
        200,
        r#"{"data":[{"id":"q","max_model_len":100000}]}"#,
    )));
    let (home, folder) = (temp("perm-home"), temp("perm-folder"));
    if mcp {
        std::fs::write(
            folder.join(".mcp.json"),
            r#"{"mcpServers":{"demo":{"command":"/usr/bin/true"}}}"#,
        )
        .unwrap();
        notchling_agent::trust::trust(&home, &folder).unwrap();
    }
    let (server, client_end) = pipe::pair();
    let (done_tx, done) = channel();
    let (path, http) = (home.to_path_buf(), fake.clone());
    let mut map = MapEnv::default();
    for (k, v) in env {
        map.0.insert(k.to_string(), v.to_string());
    }
    std::thread::spawn(move || {
        let mut deps = Deps {
            env: Box::new(map),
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
    let (tx, held) = channel();
    let client = Arc::new(Client {
        conn: OnceLock::new(),
        scripted: Mutex::new(HashMap::new()),
        seen: Mutex::new(Vec::new()),
        notes: Mutex::new(Vec::new()),
        arrived: Mutex::new(tx),
        cancel_first: AtomicBool::new(false),
        failing: Mutex::new(HashSet::new()),
    });
    let conn = Connection::over(client_end.reader, client_end.writer, "agent");
    client.conn.set(conn.clone()).ok();
    conn.start(client.clone());
    Rig {
        conn,
        client,
        held,
        done,
        fake,
        home,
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

    fn begin(&self, mode: &str) -> String {
        self.ask("initialize", json!({"protocolVersion": 1}))
            .unwrap();
        let made = self
            .ask(
                "session/new",
                json!({"cwd": self.folder.canonicalize().unwrap().display().to_string(), "mcpServers": [],
                    "_meta": {"model": "q", "context": 5000000, "mode": mode}}),
            )
            .unwrap();
        made["sessionId"].as_str().unwrap().to_string()
    }

    fn prompt(&self, id: &str, text: &str) -> Receiver<Result<Value, String>> {
        self.call(
            "session/prompt",
            json!({"sessionId": id, "prompt": [{"type": "text", "text": text}]}),
        )
    }

    fn hold(&self) -> (Value, String) {
        self.held.recv_timeout(WAIT).expect("no request arrived")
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

    fn notes(&self, method: &str) -> Vec<Value> {
        self.client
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

    fn lines(&self, id: &str) -> Vec<Value> {
        let mut found = Vec::new();
        collect(&self.home.join("sessions"), id, &mut found);
        found
    }

    fn permissions(&self, id: &str) -> Vec<String> {
        self.lines(id)
            .iter()
            .filter(|l| l["t"] == "permission")
            .map(|l| l["state"].as_str().unwrap().to_string())
            .collect()
    }

    fn finish(self) -> i32 {
        self.conn.close();
        self.done
            .recv_timeout(WAIT)
            .expect("the server never ended")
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

fn write_call(rig: &Rig, call: &str, name: &str, content: &str) {
    let target = rig.folder.canonicalize().unwrap().join(name);
    rig.fake.push(Ok(tool_answer(
        call,
        "Write",
        &json!({"file_path": target.display().to_string(), "content": content}).to_string(),
    )));
}

fn big_tool_answer(id: &str, name: &str, args: &str) -> ScriptedAnswer {
    let mut chunks = vec![call_chunk(0, Some(id), Some(name), "")];
    let chars: Vec<char> = args.chars().collect();
    for piece in chars.chunks(8192) {
        let text: String = piece.iter().collect();
        chunks.push(call_chunk(0, None, None, &text));
    }
    chunks.push(finish_chunk("tool_calls"));
    chunks.push(usage_chunk(20, 5));
    ScriptedAnswer::split(200, &sse(&chunks), 1 << 16)
}

fn option_ids(request: &Value) -> Vec<String> {
    request["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["optionId"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn ask_mode_asks_before_an_edit_and_allow_once_runs_it() {
    let rig = start(&[], false);
    write_call(&rig, "c1", "made.txt", "hello");
    rig.fake.push(Ok(text_answer("done")));
    let id = rig.begin("ask");
    let turn = rig.prompt(&id, "write it");
    let (rpc, method) = rig.hold();
    assert_eq!(method, "session/request_permission");
    let asked = rig.requests("session/request_permission").remove(0);
    assert_eq!(asked["sessionId"], id);
    assert_eq!(asked["toolCall"]["toolCallId"], "c1");
    assert_eq!(asked["toolCall"]["title"], "Write");
    assert_eq!(asked["toolCall"]["kind"], "edit");
    let diff = &asked["toolCall"]["content"][0];
    assert_eq!(diff["type"], "diff");
    assert_eq!(diff["newText"], "hello");
    assert!(diff["oldText"].is_null());
    assert!(diff["path"].as_str().unwrap().ends_with("made.txt"));
    assert_eq!(
        option_ids(&asked),
        ["allow_once", "allow_session", "allow_always", "reject_once"]
    );
    assert!(!rig.folder.join("made.txt").exists());
    rig.conn.respond(&rpc, selected("allow_once"));
    let done = turn.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    assert_eq!(
        std::fs::read_to_string(rig.folder.join("made.txt")).unwrap(),
        "hello"
    );
    assert_eq!(rig.permissions(&id), ["waiting", "allow"]);
    assert_eq!(rig.updates("tool_call_update")[0]["status"], "completed");
    assert_eq!(rig.finish(), 0);
}

#[test]
fn an_edit_shows_the_replaced_text() {
    let rig = start(&[], false);
    std::fs::write(rig.folder.join("a.txt"), "one two").unwrap();
    let path = rig.folder.join("a.txt").display().to_string();
    rig.fake.push(Ok(tool_answer(
        "r1",
        "Read",
        &json!({"file_path": path, "offset": null, "limit": null}).to_string(),
    )));
    rig.fake.push(Ok(tool_answer(
        "e1",
        "Edit",
        &json!({"file_path": path, "old_string": "two", "new_string": "three", "replace_all": null})
            .to_string(),
    )));
    rig.fake.push(Ok(text_answer("done")));
    rig.script("session/request_permission", &[selected("allow_once")]);
    let id = rig.begin("ask");
    let done = rig
        .prompt(&id, "edit it")
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    let asked = rig.requests("session/request_permission").remove(0);
    let diff = &asked["toolCall"]["content"][0];
    assert_eq!(diff["oldText"], "two");
    assert_eq!(diff["newText"], "three");
    assert_eq!(
        std::fs::read_to_string(rig.folder.join("a.txt")).unwrap(),
        "one three"
    );
    rig.finish();
}

#[test]
fn deny_gives_a_denied_tool_result() {
    let rig = start(&[], false);
    write_call(&rig, "c1", "no.txt", "x");
    rig.fake.push(Ok(text_answer("fine")));
    rig.script("session/request_permission", &[selected("reject_once")]);
    let id = rig.begin("ask");
    let done = rig
        .prompt(&id, "write")
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    assert!(!rig.folder.join("no.txt").exists());
    let result = &rig.updates("tool_call_update")[0];
    assert_eq!(result["status"], "failed");
    assert!(result["content"][0]["content"]["text"]
        .as_str()
        .unwrap()
        .contains("The user denied this."));
    assert_eq!(rig.permissions(&id), ["waiting", "deny"]);
    rig.finish();
}

#[test]
fn allow_for_session_does_not_ask_twice() {
    let rig = start(&[], false);
    write_call(&rig, "c1", "a.txt", "1");
    write_call(&rig, "c2", "b.txt", "2");
    rig.fake.push(Ok(text_answer("done")));
    rig.script("session/request_permission", &[selected("allow_session")]);
    let id = rig.begin("ask");
    let done = rig
        .prompt(&id, "write")
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    assert_eq!(rig.requests("session/request_permission").len(), 1);
    assert!(rig.folder.join("a.txt").exists());
    assert!(rig.folder.join("b.txt").exists());
    rig.finish();
}

fn read_and_edit(rig: &Rig, name: &str, call: &str) {
    let path = rig
        .folder
        .canonicalize()
        .unwrap()
        .join(name)
        .display()
        .to_string();
    rig.fake.push(Ok(tool_answer(
        &format!("r{call}"),
        "Read",
        &json!({"file_path": path, "offset": null, "limit": null}).to_string(),
    )));
    rig.fake.push(Ok(tool_answer(
        &format!("e{call}"),
        "Edit",
        &json!({"file_path": path, "old_string": "old", "new_string": "new", "replace_all": null})
            .to_string(),
    )));
}

#[test]
fn always_saves_a_rule_in_the_home() {
    let rig = start(&[], false);
    for name in ["a.txt", "b.txt"] {
        std::fs::write(rig.folder.join(name), "old").unwrap();
    }
    read_and_edit(&rig, "a.txt", "1");
    read_and_edit(&rig, "b.txt", "2");
    rig.fake.push(Ok(text_answer("done")));
    rig.script("session/request_permission", &[selected("allow_always")]);
    std::fs::create_dir_all(rig.home.join("folders")).unwrap();
    let id = rig.begin("ask");
    let done = rig.prompt(&id, "edit").recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    let asked = rig.requests("session/request_permission");
    assert_eq!(asked.len(), 1, "{asked:#?}");
    assert_eq!(
        option_ids(&asked[0]),
        ["allow_once", "allow_session", "allow_always", "reject_once"]
    );
    for name in ["a.txt", "b.txt"] {
        assert_eq!(
            std::fs::read_to_string(rig.folder.join(name)).unwrap(),
            "new"
        );
    }
    let saved: Vec<_> = std::fs::read_dir(rig.home.join("folders"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    assert_eq!(saved.len(), 1, "{saved:?}");
    let text = std::fs::read_to_string(&saved[0]).unwrap();
    assert!(text.contains("Edit("), "{text}");
    rig.finish();
}

#[test]
fn an_unknown_option_is_a_no() {
    let rig = start(&[], false);
    write_call(&rig, "c1", "a.txt", "1");
    rig.fake.push(Ok(text_answer("done")));
    rig.script("session/request_permission", &[selected("allow_forever")]);
    let id = rig.begin("ask");
    rig.prompt(&id, "write")
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    assert!(!rig.folder.join("a.txt").exists());
    rig.finish();
}

#[test]
fn cancel_while_waiting_ends_the_turn_cancelled() {
    let rig = start(&[], false);
    write_call(&rig, "c1", "a.txt", "1");
    rig.fake.push(Ok(text_answer("never asked")));
    let id = rig.begin("ask");
    let turn = rig.prompt(&id, "write");
    rig.hold();
    rig.conn.notify("session/cancel", json!({"sessionId": id}));
    let done = turn.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(done["stopReason"], "cancelled");
    assert!(!rig.folder.join("a.txt").exists());
    let gone = rig.notes("_notchling/prompt_withdrawn");
    assert_eq!(gone[0]["kind"], "permission");
    assert_eq!(gone[0]["reason"], "cancelled");
    assert_eq!(rig.finish(), 0);
}

#[test]
fn the_ask_tool_round_trips() {
    let rig = start(&[], false);
    rig.fake.push(Ok(tool_answer(
        "q1",
        "Ask",
        &json!({"question": "Which colour?", "options": ["red", "blue"]}).to_string(),
    )));
    rig.fake.push(Ok(text_answer("blue it is")));
    rig.script("_notchling/ask", &[json!({"answer": "blue"})]);
    let id = rig.begin("ask");
    let done = rig.prompt(&id, "pick").recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    let asked = rig.requests("_notchling/ask").remove(0);
    assert_eq!(asked["sessionId"], id);
    assert_eq!(asked["toolCallId"], "q1");
    assert_eq!(asked["question"], "Which colour?");
    assert_eq!(asked["options"], json!(["red", "blue"]));
    let result = &rig.updates("tool_call_update")[0];
    assert_eq!(result["status"], "completed");
    assert_eq!(
        result["content"][0]["content"]["text"],
        "The user answered: blue"
    );
    rig.finish();
}

#[test]
fn an_ask_with_no_answer_tells_the_model_to_decide() {
    let rig = start(&[], false);
    rig.fake.push(Ok(tool_answer(
        "q1",
        "Ask",
        &json!({"question": "Which?", "options": null}).to_string(),
    )));
    rig.fake.push(Ok(text_answer("ok")));
    rig.script("_notchling/ask", &[json!({})]);
    let id = rig.begin("ask");
    rig.prompt(&id, "pick").recv_timeout(WAIT).unwrap().unwrap();
    let result = &rig.updates("tool_call_update")[0];
    assert_eq!(result["status"], "failed");
    assert!(result["content"][0]["content"]["text"]
        .as_str()
        .unwrap()
        .contains("no answer"));
    rig.finish();
}

#[test]
fn a_prompt_nobody_answers_is_denied_after_the_wait() {
    let rig = start(&[("NOTCHLING_AGENT_PROMPT_WAIT_MS", "300")], false);
    write_call(&rig, "c1", "a.txt", "1");
    rig.fake.push(Ok(text_answer("ok")));
    let id = rig.begin("ask");
    let done = rig
        .prompt(&id, "write")
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    assert!(!rig.folder.join("a.txt").exists());
    assert_eq!(rig.permissions(&id), ["waiting", "unanswered"]);
    assert_told_nobody_answered(&rig);
    assert_eq!(
        rig.notes("_notchling/prompt_withdrawn")[0]["reason"],
        "timeout"
    );
    rig.finish();
}

#[test]
fn eof_while_waiting_ends_the_server() {
    let rig = start(&[], false);
    write_call(&rig, "c1", "a.txt", "1");
    let id = rig.begin("ask");
    let _turn = rig.prompt(&id, "write");
    rig.hold();
    assert_eq!(rig.finish(), 0);
}

#[test]
fn an_mcp_server_is_asked_before_it_starts() {
    let rig = start(&[], true);
    rig.script("session/request_permission", &[selected("reject_once")]);
    let id = rig.begin("ask");
    let asked = rig.requests("session/request_permission").remove(0);
    assert_eq!(asked["sessionId"], id);
    assert_eq!(asked["toolCall"]["title"], "MCP server");
    assert_eq!(
        option_ids(&asked),
        ["allow_once", "allow_session", "allow_always", "reject_once"]
    );
    let notes = rig.notes("_notchling/note");
    assert!(notes
        .iter()
        .any(|n| n["text"].as_str().unwrap().contains("was not approved")));
    rig.finish();
}

#[test]
fn an_answer_that_arrives_with_a_cancel_never_runs_the_tool() {
    let rig = start(&[], false);
    write_call(&rig, "c1", "a.txt", "1");
    rig.fake.push(Ok(text_answer("never")));
    rig.script("session/request_permission", &[selected("allow_once")]);
    rig.client.cancel_first.store(true, Ordering::SeqCst);
    let id = rig.begin("ask");
    let done = rig
        .prompt(&id, "write")
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    assert_eq!(done["stopReason"], "cancelled");
    assert!(!rig.folder.join("a.txt").exists());
    assert_eq!(rig.finish(), 0);
}

#[test]
fn a_secret_across_the_clip_is_masked_and_a_huge_edit_still_arrives() {
    let mut env = vec![
        ("OPENROUTER_TOKEN", KEY),
        ("OPENROUTER_URL", "https://openrouter.ai/api/v1"),
    ];
    env.push(("NOTCHLING_AGENT_PROMPT_WAIT_MS", "30000"));
    let rig = start(&env, false);
    let repeated = format!("{KEY}-").repeat(20_000);
    let target = rig.folder.canonicalize().unwrap().join("big.txt");
    rig.fake.push(Ok(big_tool_answer(
        "c1",
        "Write",
        &json!({"file_path": target.display().to_string(), "content": repeated}).to_string(),
    )));
    rig.fake.push(Ok(text_answer("done")));
    rig.fake.push(Ok(text_answer("done")));
    rig.script("session/request_permission", &[selected("allow_once")]);
    rig.ask("initialize", json!({"protocolVersion": 1}))
        .unwrap();
    let made = rig
        .ask(
            "session/new",
            json!({"cwd": rig.folder.canonicalize().unwrap().display().to_string(), "mcpServers": [],
                "_meta": {"model": "q", "context": 5000000, "mode": "ask", "endpoint": "openrouter"}}),
        )
        .unwrap();
    let id = made["sessionId"].as_str().unwrap().to_string();
    rig.prompt(&id, "write")
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    let asked = rig.requests("session/request_permission").remove(0);
    let text = asked["toolCall"]["content"][0]["newText"].as_str().unwrap();
    assert!(text.len() < 60 * 1024);
    assert!(!text.contains("sk-test-"), "{}", &text[..80]);
    assert!(text.contains("***"));
    assert!(!asked.to_string().contains("sk-test-"));
}

#[test]
fn a_huge_two_sided_edit_fits_the_line_and_gets_answered() {
    let rig = start(&[], false);
    let path = rig.folder.canonicalize().unwrap().join("a.txt");
    let old = "\u{1}".repeat(200_000);
    std::fs::write(&path, &old).unwrap();
    let file = path.display().to_string();
    rig.fake.push(Ok(tool_answer(
        "r1",
        "Read",
        &json!({"file_path": file, "offset": null, "limit": null}).to_string(),
    )));
    rig.fake.push(Ok(big_tool_answer(
        "e1",
        "Edit",
        &json!({"file_path": file, "old_string": old, "new_string": "\u{2}".repeat(200_000), "replace_all": null})
            .to_string(),
    )));
    rig.fake.push(Ok(text_answer("done")));
    rig.fake.push(Ok(text_answer("done")));
    rig.script("session/request_permission", &[selected("allow_once")]);
    let id = rig.begin("ask");
    let done = rig.prompt(&id, "edit").recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    let asked = rig.requests("session/request_permission").remove(0);
    assert!(asked.to_string().len() < 1 << 20);
}

#[test]
fn the_permission_call_carries_the_raw_input_and_locations() {
    let rig = start(&[], false);
    rig.fake.push(Ok(tool_answer(
        "b1",
        "Bash",
        &json!({"command": "echo hi", "timeout": null, "description": null, "unsandboxed": false})
            .to_string(),
    )));
    rig.fake.push(Ok(text_answer("done")));
    rig.script("session/request_permission", &[selected("reject_once")]);
    let id = rig.begin("ask");
    rig.prompt(&id, "run").recv_timeout(WAIT).unwrap().unwrap();
    let asked = rig.requests("session/request_permission").remove(0);
    let call = &asked["toolCall"];
    assert_eq!(call["status"], "in_progress");
    assert_eq!(call["name"], "Bash");
    assert_eq!(call["kind"], "execute");
    assert_eq!(call["rawInput"]["command"], "echo hi");
    drop(rig);
    let rig = start(&[], false);
    write_call(&rig, "c1", "loc.txt", "x");
    rig.fake.push(Ok(text_answer("done")));
    rig.script("session/request_permission", &[selected("reject_once")]);
    let id = rig.begin("ask");
    rig.prompt(&id, "write")
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    let asked = rig.requests("session/request_permission").remove(0);
    assert!(asked["toolCall"]["locations"][0]["path"]
        .as_str()
        .unwrap()
        .ends_with("loc.txt"));
}

#[test]
fn cancel_during_the_mcp_prompt_denies_it_and_the_session_starts() {
    let rig = start(&[], true);
    rig.ask("initialize", json!({"protocolVersion": 1}))
        .unwrap();
    let new = rig.call(
        "session/new",
        json!({"cwd": rig.folder.canonicalize().unwrap().display().to_string(), "mcpServers": [],
            "_meta": {"model": "q", "context": 5000000, "mode": "ask"}}),
    );
    rig.hold();
    rig.conn.notify("session/cancel", json!({}));
    let made = new.recv_timeout(WAIT).unwrap().unwrap();
    assert!(made["sessionId"].is_string());
    let notes = rig.notes("_notchling/note");
    assert!(notes
        .iter()
        .any(|n| n["text"].as_str().unwrap().contains("was not approved")));
    assert_eq!(
        rig.notes("_notchling/prompt_withdrawn")[0]["reason"],
        "cancelled"
    );
}

#[test]
fn a_huge_wait_does_not_panic() {
    let rig = start(
        &[("NOTCHLING_AGENT_PROMPT_WAIT_MS", "18446744073709551615")],
        false,
    );
    write_call(&rig, "c1", "a.txt", "1");
    rig.fake.push(Ok(text_answer("done")));
    let id = rig.begin("ask");
    let turn = rig.prompt(&id, "write");
    let (rpc, _) = rig.hold();
    rig.conn.respond(&rpc, selected("allow_once"));
    let done = turn.recv_timeout(WAIT).unwrap().unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    assert!(rig.folder.join("a.txt").exists());
}

#[test]
fn an_error_answer_is_a_no_without_a_withdrawn_notice() {
    let rig = start(&[], false);
    write_call(&rig, "c1", "a.txt", "1");
    rig.fake.push(Ok(text_answer("done")));
    rig.client
        .failing
        .lock()
        .unwrap()
        .insert("session/request_permission".into());
    let id = rig.begin("ask");
    let done = rig
        .prompt(&id, "write")
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    assert_eq!(done["stopReason"], "end_turn");
    assert!(!rig.folder.join("a.txt").exists());
    assert!(rig.notes("_notchling/prompt_withdrawn").is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn the_card_says_that_the_same_command_already_ran_in_the_sandbox() {
    let rig = start(&[], false);
    let input = json!({"command": "echo made-up"});
    let again = json!({"command": "echo made-up", "unsandboxed": true});
    for (id, input) in [("n1", input), ("n2", again)] {
        rig.fake
            .push(Ok(tool_answer(id, "Bash", &input.to_string())));
    }
    rig.fake.push(Ok(text_answer("done")));
    let answers = [selected("allow_once"), selected("reject_once")];
    rig.script("session/request_permission", &answers);
    let id = rig.begin("ask");
    rig.prompt(&id, "run").recv_timeout(WAIT).unwrap().unwrap();
    let asked = rig.requests("session/request_permission");
    let titles: Vec<_> = asked.iter().map(|ask| &ask["toolCall"]["title"]).collect();
    let told = "Bash [It already ran in the sandbox, so some steps may be done.]";
    assert_eq!(titles, ["Bash", told]);
}

#[test]
fn the_card_of_a_call_with_the_network_says_so() {
    let rig = start(&[], false);
    let input = json!({"command": "curl -s https://files.example/a", "network": true});
    rig.fake
        .push(Ok(tool_answer("n1", "Bash", &input.to_string())));
    rig.fake.push(Ok(text_answer("done")));
    rig.script("session/request_permission", &[selected("reject_once")]);
    let id = rig.begin("ask");
    rig.prompt(&id, "run").recv_timeout(WAIT).unwrap().unwrap();
    let asked = rig.requests("session/request_permission").remove(0);
    let call = &asked["toolCall"];
    assert_eq!(call["name"], "Bash");
    assert_eq!(call["title"], "Bash [with the network]");
    assert_eq!(call["rawInput"]["network"], true);
    let detail = call["_meta"]["notchling"]["detail"].as_str().unwrap();
    assert!(
        detail.starts_with("curl -s https://files.example/a [with the network]"),
        "{detail}"
    );
}

fn assert_told_nobody_answered(rig: &Rig) {
    let result = &rig.updates("tool_call_update")[0];
    let told = result["content"][0]["content"]["text"].as_str().unwrap();
    assert!(
        told.contains("Nobody answered in time, so this wasn't run."),
        "{told}"
    );
    assert!(told.contains("Don't repeat this call right away"), "{told}");
    assert!(told.contains("say in your reply what you need"), "{told}");
    assert!(!told.contains("denied"), "{told}");
}

#[test]
fn a_prompt_the_daemon_gave_up_on_is_not_a_denial() {
    let rig = start(&[], false);
    write_call(&rig, "c1", "a.txt", "1");
    rig.fake.push(Ok(text_answer("ok")));
    rig.script(
        "session/request_permission",
        &[
            json!({"outcome": {"outcome": "selected", "optionId": "reject_once"},
            "_meta": {"notchling": {"unanswered": true}}}),
        ],
    );
    let id = rig.begin("ask");
    rig.prompt(&id, "write")
        .recv_timeout(WAIT)
        .unwrap()
        .unwrap();
    assert!(!rig.folder.join("a.txt").exists());
    assert_eq!(rig.permissions(&id), ["waiting", "unanswered"]);
    assert_told_nobody_answered(&rig);
    rig.finish();
}
