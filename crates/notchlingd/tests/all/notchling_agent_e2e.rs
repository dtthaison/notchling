#![cfg(unix)]

use crate::common;

use common::{connect, scratch, Daemon};
use notchling_agent::endpoints::{Registry, Saved, FILE};
use notchling_local_api::{Client, ClientKind};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(40);
const GATE_CAP: Duration = Duration::from_secs(45);
const IO_CAP: Duration = Duration::from_secs(30);
const DEADLINE: Duration = Duration::from_secs(280);

static DAEMON_PID: AtomicU32 = AtomicU32::new(0);
static SCRATCH: OnceLock<PathBuf> = OnceLock::new();

fn text_chunk(text: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {"content": text}}]})
}

fn finish_chunk(reason: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {}, "finish_reason": reason}]})
}

fn usage_chunk(input: u64, output: u64) -> Value {
    json!({"choices": [], "usage": {"prompt_tokens": input, "completion_tokens": output}})
}

fn call_chunk(name: &str, args: &str) -> Value {
    json!({"choices": [{"index": 0, "delta": {"tool_calls": [{
        "index": 0, "id": "call_1", "type": "function",
        "function": {"name": name, "arguments": args}
    }]}}]})
}

struct Fake {
    url: String,
    gate: Mutex<u64>,
    wake: Condvar,
    waiting: AtomicUsize,
    hits: Mutex<Vec<Value>>,
}

impl Fake {
    fn start(folder: &Path) -> Arc<Fake> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = Arc::new(Fake {
            url: format!("http://127.0.0.1:{port}/v1"),
            gate: Mutex::new(0),
            wake: Condvar::new(),
            waiting: AtomicUsize::new(0),
            hits: Mutex::new(Vec::new()),
        });
        let serving = fake.clone();
        let folder = folder.to_path_buf();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let fake = serving.clone();
                let folder = folder.clone();
                std::thread::spawn(move || fake.serve(stream, &folder));
            }
        });
        fake
    }

    fn release(&self) {
        *self.gate.lock().unwrap() += 1;
        self.wake.notify_all();
    }

    fn hold(&self) {
        let mut gate = self.gate.lock().unwrap();
        let started = *gate;
        let deadline = Instant::now() + GATE_CAP;
        self.waiting.fetch_add(1, Ordering::SeqCst);
        while *gate == started {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            gate = self.wake.wait_timeout(gate, left).unwrap().0;
        }
        self.waiting.fetch_sub(1, Ordering::SeqCst);
    }

    fn holding(&self) -> usize {
        self.waiting.load(Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<Value> {
        self.hits.lock().unwrap().clone()
    }

    fn saw(&self, needle: &str) -> bool {
        self.requests()
            .iter()
            .any(|body| body.to_string().contains(needle))
    }

    fn saw_last(&self, needle: &str) -> bool {
        self.requests().iter().any(|body| {
            body["messages"]
                .as_array()
                .and_then(|m| m.last())
                .is_some_and(|m| m.to_string().contains(needle))
        })
    }

    fn shape(&self) -> String {
        self.requests()
            .iter()
            .map(|body| {
                let messages = body["messages"].as_array().cloned().unwrap_or_default();
                let tail: Vec<String> = messages
                    .iter()
                    .rev()
                    .take(3)
                    .map(|m| {
                        format!(
                            "{}:{}",
                            m["role"],
                            m["content"]
                                .to_string()
                                .chars()
                                .take(40)
                                .collect::<String>()
                        )
                    })
                    .collect();
                tail.join(" | ")
            })
            .collect::<Vec<_>>()
            .join(" // ")
    }

    fn steered_after_tool(&self, needle: &str) -> bool {
        self.requests().iter().any(|body| {
            let Some(messages) = body["messages"].as_array() else {
                return false;
            };
            let [.., before, last] = messages.as_slice() else {
                return false;
            };
            before["role"] == "tool" && last["role"] == "user" && last.to_string().contains(needle)
        })
    }

    fn tool_results(&self) -> Vec<String> {
        self.requests()
            .iter()
            .filter_map(|body| body["messages"].as_array()?.last().cloned())
            .filter(|m| m["role"] == "tool")
            .map(|m| m["content"].to_string())
            .collect()
    }

    fn serve(&self, stream: TcpStream, folder: &Path) {
        let _ = stream.set_read_timeout(Some(IO_CAP));
        let _ = stream.set_write_timeout(Some(IO_CAP));
        let Ok(mut writer) = stream.try_clone() else {
            return;
        };
        let mut reader = BufReader::new(stream);
        let mut first = String::new();
        if reader.read_line(&mut first).is_err() {
            return;
        }
        let mut length = 0usize;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            let line = line.trim().to_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(n) = line.strip_prefix("content-length:") {
                length = n.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0u8; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        if first.contains("/models") {
            let models = json!({"data": [{"id": "fake-a"}, {"id": "fake-b"}]}).to_string();
            let _ = write!(
                writer,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{models}",
                models.len()
            );
            return;
        }
        let request: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        self.hits.lock().unwrap().push(request.clone());
        let last = request["messages"]
            .as_array()
            .and_then(|m| m.last().cloned())
            .unwrap_or(Value::Null);
        let text = if last["content"].is_string() {
            last["content"].as_str().unwrap_or("").to_string()
        } else {
            last["content"].to_string()
        };
        let text = match text.strip_prefix("Folder: ") {
            Some(rest) => rest.rsplit("\n\n").next().unwrap_or(rest).to_string(),
            None => text,
        };
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
        if writer.write_all(head.as_bytes()).is_err() {
            return;
        }
        let send = |writer: &mut TcpStream, chunk: &Value| -> bool {
            writer
                .write_all(format!("data: {chunk}\n\n").as_bytes())
                .and_then(|_| writer.flush())
                .is_ok()
        };
        let mut tail = vec![];
        if last["role"] == "tool" {
            tail.push(text_chunk(&format!("Tool finished: {text}")));
            tail.push(finish_chunk("stop"));
        } else if text.contains("HOLDME") {
            if !send(&mut writer, &text_chunk("working")) {
                return;
            }
            self.hold();
            tail.push(text_chunk(" and done"));
            tail.push(finish_chunk("stop"));
        } else if text.contains("HOLDTOOL") {
            if !send(&mut writer, &text_chunk("working")) {
                return;
            }
            self.hold();
            let args = json!({"file_path": folder.join("seed.txt").to_string_lossy()});
            tail.push(call_chunk("Read", &args.to_string()));
            tail.push(finish_chunk("tool_calls"));
        } else if text.contains("WRITEFILE") {
            let args = json!({
                "file_path": folder.join("out.txt").to_string_lossy(),
                "content": "written by the fake"
            });
            tail.push(call_chunk("Write", &args.to_string()));
            tail.push(finish_chunk("tool_calls"));
        } else if text.contains("ASKCOLOR") {
            let args = json!({"question": "Pick a colour", "options": ["red", "blue"]});
            tail.push(call_chunk("Ask", &args.to_string()));
            tail.push(finish_chunk("tool_calls"));
        } else {
            tail.push(text_chunk(&format!("ok: {text}")));
            tail.push(finish_chunk("stop"));
        }
        tail.push(usage_chunk(10, 3));
        for chunk in &tail {
            if !send(&mut writer, chunk) {
                return;
            }
        }
        let _ = writer.write_all(b"data: [DONE]\n\n");
        let _ = writer.flush();
    }
}

fn until<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> Result<T, String> {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if let Some(found) = probe() {
            return Ok(found);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(format!("timed out waiting for {what}"))
}

struct Env {
    app: Client,
    root: PathBuf,
    folder: PathBuf,
    fake: Arc<Fake>,
    id: String,
}

impl Env {
    fn call(&mut self, op: &str, args: Value) -> Result<Value, String> {
        self.app
            .call(op, args)
            .map_err(|e| format!("{op} failed: {e:?}"))
    }

    fn state(&mut self) -> Value {
        let id = self.id.clone();
        self.app
            .call("agent.state", json!({"id": id}))
            .unwrap_or(Value::Null)
    }

    fn bare(&self) -> String {
        self.id.trim_start_matches("notchling:").to_string()
    }

    fn transcript_path(&self) -> Option<PathBuf> {
        let name = format!("{}.jsonl", self.bare());
        let mut todo = vec![self.root.join("notchling/agent/sessions")];
        while let Some(dir) = todo.pop() {
            for entry in std::fs::read_dir(&dir).ok()?.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    todo.push(path);
                } else if path.file_name().is_some_and(|n| *n == *name) {
                    return Some(path);
                }
            }
        }
        None
    }

    fn transcript(&self) -> String {
        self.transcript_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default()
    }

    fn working(&mut self) -> bool {
        self.state()["working"] == json!(true)
    }

    fn idle(&mut self) -> Result<(), String> {
        until("the session to be open and idle", || {
            let state = self.state();
            (state["open"] == json!(true) && state["working"] == json!(false)).then_some(())
        })
    }

    fn working_on_hold(&mut self) -> Result<(), String> {
        until("a turn held at the endpoint", || {
            (self.fake.holding() > 0 && self.working()).then_some(())
        })
    }

    fn send(&mut self, text: &str, delivery: Option<&str>) -> Result<Value, String> {
        let mut args = json!({"id": self.id, "text": text});
        if let Some(d) = delivery {
            args["delivery"] = json!(d);
        }
        self.call("session.send", args)
    }

    fn said(&self, text: &str) -> Result<(), String> {
        until(&format!("the transcript to hold {text:?}"), || {
            self.transcript().contains(text).then_some(())
        })
        .map_err(|e| {
            let seen = self.transcript();
            let tail: String = seen
                .chars()
                .rev()
                .take(2500)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            format!(
                "{e}; requests {:?}; transcript tail {tail}",
                self.fake
                    .requests()
                    .iter()
                    .map(|r| r["messages"]
                        .to_string()
                        .chars()
                        .take(200)
                        .collect::<String>())
                    .collect::<Vec<_>>()
            )
        })
    }

    fn queue_rows(&mut self) -> Vec<Value> {
        self.listed_rows().unwrap_or_default()
    }

    fn listed_rows(&mut self) -> Result<Vec<Value>, String> {
        let id = self.id.clone();
        let listed = self.call("outbox.list", json!({"session": id}))?;
        listed
            .as_array()
            .cloned()
            .ok_or_else(|| format!("outbox.list answered {listed}"))
    }
}

fn app_of(root: &Path) -> Client {
    let mut app = connect(root, ClientKind::App);
    app.set_timeout(Duration::from_secs(30));
    app.call("settings.set_acting", json!({"on": true}))
        .unwrap();
    app
}

fn open_world(dir: &Path) -> (Daemon, Env) {
    let root = dir.join("root");
    let home = common::home(dir);
    let folder = dir.join("project");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("seed.txt"), "seed\n").unwrap();
    std::fs::create_dir_all(root.join("notchling")).unwrap();
    let fake = Fake::start(&folder);
    let mut endpoints = Registry::default();
    let mut saved = Saved::new("fake", "custom", &fake.url);
    saved.models = vec!["fake-a".into(), "fake-b".into()];
    endpoints.upsert(saved);
    endpoints.save(&root.join("notchling").join(FILE)).unwrap();
    let daemon = Daemon::start_for_app(&root, &home);
    let app = app_of(&root);
    let id = String::new();
    let env = Env {
        app,
        root,
        folder,
        fake,
        id,
    };
    (daemon, env)
}

type Step = fn(&mut Env) -> Result<String, String>;

fn start(env: &mut Env) -> Result<String, String> {
    let reply = env.call(
        "session.new",
        json!({
            "tool": "notchling",
            "folder": env.folder.to_string_lossy(),
            "endpoint": "fake",
            "model": "fake-a",
            "mode": "ask",
        }),
    )?;
    let id = reply["session"]
        .as_str()
        .ok_or_else(|| format!("session.new gave no session: {reply}"))?
        .to_string();
    env.id = id.clone();
    until("the host to open", || {
        (env.state()["open"] == json!(true)).then_some(())
    })?;
    Ok(format!("{id}, hosted"))
}

fn reply(env: &mut Env) -> Result<String, String> {
    let sent = env.send("hello one", None)?;
    env.said("ok: hello one")?;
    env.idle()?;
    Ok(format!("state {}", sent["state"]))
}

fn queued(env: &mut Env) -> Result<String, String> {
    env.send("HOLDME first", None)?;
    env.working_on_hold()?;
    let sent = env.send("queued two", None)?;
    let outbox = sent["outboxId"].as_str().unwrap_or("").to_string();
    let listed = env.queue_rows().iter().any(|r| r["id"] == json!(outbox));
    if !listed {
        env.fake.release();
        return Err(format!(
            "the queued message {outbox} is not in outbox.list: {sent}"
        ));
    }
    if env.fake.saw("queued two") {
        env.fake.release();
        return Err("the queued message reached the endpoint during the turn".into());
    }
    env.fake.release();
    until("the queued message to reach the endpoint", || {
        env.fake.saw_last("queued two").then_some(())
    })?;
    env.said("ok: queued two")?;
    env.idle()?;
    Ok(format!("queued as {}, sent after the turn", sent["state"]))
}

fn steer(env: &mut Env) -> Result<String, String> {
    env.send("HOLDTOOL base", None)?;
    env.working_on_hold()?;
    let sent = env.send("steer three", Some("steer"))?;
    let outbox = sent["outboxId"].as_str().unwrap_or("").to_string();
    let handed = until("the steer to be handed to the running host", || {
        env.queue_rows()
            .iter()
            .any(|r| r["id"] == json!(outbox) && r["state"] == "in_queue")
            .then_some(())
    });
    env.fake.release();
    handed?;
    until(
        "the steer to join the running turn after its tool result",
        || env.fake.steered_after_tool("steer three").then_some(()),
    )
    .map_err(|e| format!("{e}; requests {}", env.fake.shape()))?;
    env.said("steer three")?;
    env.idle()?;
    Ok(format!("steer row {}", sent["state"]))
}

fn take_back(env: &mut Env) -> Result<String, String> {
    let taken = take_back_held(env);
    env.fake.release();
    let idle = env.idle();
    taken?;
    idle?;
    if env.fake.saw("never four") || env.fake.saw("never five") {
        return Err("a message that was taken back reached the endpoint".into());
    }
    Ok("session.take_back removed the queued one, then the one in the host".into())
}

fn take_back_held(env: &mut Env) -> Result<(), String> {
    env.send("HOLDME hold", None)?;
    env.working_on_hold()?;
    let four = env.send("never four", None)?;
    let four = four["outboxId"].as_str().unwrap_or("").to_string();
    until("the first message to wait in the host queue", || {
        env.queue_rows()
            .iter()
            .any(|r| r["id"] == json!(four) && r["state"] == "in_queue")
            .then_some(())
    })?;
    let five = env.send("never five", None)?;
    let five = five["outboxId"].as_str().unwrap_or("").to_string();
    let state = |rows: &[Value], id: &str| {
        let row = rows.iter().find(|r| r["id"] == json!(id));
        row.and_then(|r| r["state"].as_str().map(str::to_string))
    };
    let before = env.listed_rows()?;
    let behind = (state(&before, &four), state(&before, &five));
    if behind != (Some("in_queue".into()), Some("queued".into())) {
        return Err(format!("the two waiting messages are {}", json!(before)));
    }
    let id = env.id.clone();
    let newest = env.call("session.take_back", json!({"id": id}));
    let after_newest = env.listed_rows()?;
    let oldest = env.call("session.take_back", json!({"id": id}));
    let after_oldest = env.listed_rows()?;
    for (name, taken) in [("newest", newest), ("oldest", oldest)] {
        let taken = taken.map_err(|e| format!("take back of the {name}: {e}"))?;
        if taken["taken"] != json!(true) {
            return Err(format!("take back of the {name} answered {taken}"));
        }
    }
    let left = (state(&after_newest, &four), state(&after_newest, &five));
    if left != (Some("in_queue".into()), None) {
        return Err(format!("the newest take back left {}", json!(after_newest)));
    }
    if state(&after_oldest, &four).is_some() || state(&after_oldest, &five).is_some() {
        return Err(format!("the oldest take back left {}", json!(after_oldest)));
    }
    Ok(())
}

fn permission(env: &mut Env) -> Result<String, String> {
    env.send("WRITEFILE please", None)?;
    let prompt = until("a permission prompt", || {
        let rows = env.app.call("prompts.list", json!({})).ok()?;
        rows.as_array()?
            .iter()
            .find(|p| p["rpcId"].is_u64() || p["rpcId"].is_string() || p["rpcId"].is_i64())
            .cloned()
    })?;
    let option = prompt["options"]
        .as_array()
        .and_then(|o| o.iter().find(|o| o["kind"] == "allow_once"))
        .and_then(|o| o["id"].as_str())
        .ok_or_else(|| format!("no allow_once option in {prompt}"))?
        .to_string();
    let answered = env.call(
        "agent.permission",
        json!({"id": env.id, "rpcId": prompt["rpcId"], "optionId": option}),
    )?;
    until("the file to be written", || {
        env.folder.join("out.txt").exists().then_some(())
    })?;
    env.said("Tool finished")?;
    env.idle()?;
    Ok(format!("answered {answered}"))
}

fn ask(env: &mut Env) -> Result<String, String> {
    env.send("ASKCOLOR now", None)?;
    let row = until("an Ask row", || {
        let rows = env.app.call("ask.list", json!({})).ok()?;
        rows.as_array()?
            .iter()
            .find(|r| r["state"] == "open")
            .cloned()
    })?;
    let answered = env.call("ask.answer", json!({"id": row["id"], "text": "blue"}))?;
    until("the answer to reach the endpoint", || {
        env.fake
            .tool_results()
            .iter()
            .any(|r| r.contains("blue"))
            .then_some(())
    })?;
    env.idle()?;
    Ok(format!("answered {answered}"))
}

fn set_model(env: &mut Env) -> Result<String, String> {
    let applied = env.call(
        "agent.set_option",
        json!({"id": env.id, "config": "model", "value": "fake-b"}),
    )?;
    if applied["applied"] != json!(true) {
        return Err(format!("the host did not apply the model: {applied}"));
    }
    env.send("after model", None)?;
    env.said("ok: after model")?;
    let last = env
        .fake
        .requests()
        .last()
        .map(|r| r["model"].clone())
        .unwrap_or(Value::Null);
    env.idle()?;
    if last != json!("fake-b") {
        return Err(format!("the next request used {last}"));
    }
    Ok("next request used fake-b".into())
}

fn interrupt(env: &mut Env) -> Result<String, String> {
    env.send("HOLDME interrupt", None)?;
    env.working_on_hold()?;
    let sent = env.call("session.interrupt", json!({"id": env.id}));
    env.fake.release();
    sent?;
    until("the turn to end", || {
        (!env.working() && env.state()["open"] == json!(true)).then_some(())
    })?;
    Ok("turn ended, host still open".into())
}

fn stop(env: &mut Env) -> Result<String, String> {
    env.call("session.stop", json!({"id": env.id}))?;
    until("the host to close", || {
        (env.state()["open"] == json!(false)).then_some(())
    })?;
    if env.transcript_path().is_none() {
        return Err("the transcript is gone after stop".into());
    }
    Ok("host closed, transcript kept".into())
}

fn resume(env: &mut Env) -> Result<String, String> {
    env.send("back again", None)?;
    env.said("ok: back again")?;
    env.idle()?;
    let history = env
        .fake
        .requests()
        .last()
        .map(|r| r.to_string().contains("hello one"))
        .unwrap_or(false);
    if !history {
        return Err("the resumed turn did not carry the earlier conversation".into());
    }
    Ok("host reopened with its history".into())
}

fn cost(env: &mut Env) -> Result<String, String> {
    let mut last = Value::Null;
    let found = until("tokens on the Notchling Agent channel", || {
        let v = env.app.call("cost.summary", json!({"range": "all"})).ok()?;
        last = v.clone();
        let tokens = v["summary"]["channel_tokens"].as_object()?.clone();
        tokens
            .iter()
            .find(|(k, v)| k.contains("Notchling") && v.as_f64().unwrap_or(0.0) > 0.0)
            .map(|(k, v)| format!("{k}: {v}"))
    });
    found.map_err(|e| format!("{e}; last summary {}", last["summary"]["channel_tokens"]))
}

fn search(env: &mut Env) -> Result<String, String> {
    let bare = env.bare();
    let mut last = Value::Null;
    let hit = until("search to find the session text", || {
        let v = env
            .app
            .call(
                "search.query",
                json!({"text": "hello one", "mode": "text", "limit": 20}),
            )
            .ok()?;
        last = v.clone();
        v["sessions"]
            .as_array()?
            .iter()
            .any(|s| s.to_string().contains(&bare))
            .then_some(())
    });
    hit.map(|_| "found by its text".to_string()).map_err(|e| {
        format!(
            "{e}; sessions {}",
            last["sessions"]
                .to_string()
                .chars()
                .take(300)
                .collect::<String>()
        )
    })
}

fn remove(env: &mut Env) -> Result<String, String> {
    let path = env.transcript_path().ok_or("no transcript before remove")?;
    env.call("session.remove", json!({"id": env.id}))?;
    until("the transcript to leave its folder", || {
        (!path.exists()).then_some(())
    })?;
    let rows = env.call("sessions.list", json!({}))?;
    if rows.to_string().contains(&env.bare()) {
        return Err("the row is still in sessions.list".into());
    }
    Ok("moved to the Trash, row gone".into())
}

#[test]
fn a_notchling_agent_session_walks_every_journey() {
    std::thread::spawn(|| {
        std::thread::sleep(DEADLINE);
        eprintln!("notchling_agent_e2e ran past its deadline");
        let pid = DAEMON_PID.load(Ordering::SeqCst);
        if pid != 0 {
            common::kill_tree(pid);
        }
        if let Some(dir) = SCRATCH.get() {
            let _ = std::fs::remove_dir_all(dir);
        }
        std::process::exit(3);
    });
    let dir = scratch("agent-e2e");
    let _ = SCRATCH.set(dir.0.clone());
    let (_daemon, mut env) = open_world(&dir.0);
    DAEMON_PID.store(_daemon.pid().unwrap_or(0), Ordering::SeqCst);
    let steps: Vec<(&str, Step)> = vec![
        ("1 start (session.new)", start),
        ("2 reply", reply),
        ("3 queued reply during a turn", queued),
        ("4 steer", steer),
        ("5 take back", take_back),
        ("6 permission answered", permission),
        ("7 Ask answered", ask),
        ("8 set_option model", set_model),
        ("9 interrupt", interrupt),
        ("10 stop", stop),
        ("11 reply resumes it", resume),
        ("13 cost ledger has its turns", cost),
        ("14 search finds its text", search),
        ("12 remove", remove),
    ];
    let mut table = Vec::new();
    let mut failed = 0;
    for (name, step) in steps {
        let begun = Instant::now();
        let outcome = step(&mut env);
        env.fake.release();
        let line = match &outcome {
            Ok(note) => format!("pass  {name}: {note} ({} ms)", begun.elapsed().as_millis()),
            Err(why) => {
                failed += 1;
                format!("GAP   {name}: {why}")
            }
        };
        eprintln!("{line}");
        table.push(line);
        if name.starts_with("1 ") && outcome.is_err() {
            break;
        }
    }
    assert_eq!(failed, 0, "journeys with gaps:\n{}", table.join("\n"));
}

#[test]
fn a_turn_goes_on_after_the_daemon_crashed_and_after_it_was_stopped() {
    const TOLD: &str = "Notchling restarted while you worked";
    let dir = scratch("agent-again");
    let (mut daemon, mut env) = open_world(&dir.0);
    let home = common::home(&dir.0);
    start(&mut env).unwrap();
    let told = |env: &Env| {
        let last = |body: &Value| body["messages"].as_array().and_then(|m| m.last().cloned());
        let requests = env.fake.requests();
        let asked = requests.iter().filter_map(last);
        asked.filter(|m| m.to_string().contains(TOLD)).count()
    };
    for (times, crash) in [(1, true), (2, false)] {
        env.send(&format!("HOLDME {times}"), None).unwrap();
        env.working_on_hold().unwrap();
        let list = env.root.join("notchling/turns-running.json");
        let id = env.id.clone();
        until("the running turn to be written down", || {
            let kept = std::fs::read_to_string(&list).ok()?;
            kept.contains(&id).then_some(())
        })
        .unwrap();
        if crash {
            let pid = daemon.pid().unwrap() as libc::pid_t;
            // SAFETY: signalling our own daemon by its pid.
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        daemon.stop();
        env.fake.release();
        daemon = Daemon::start_for_app(&env.root, &home);
        env.app = app_of(&env.root);
        until("the session to be told to go on", || {
            (told(&env) == times).then_some(())
        })
        .unwrap();
        env.idle().unwrap();
        env.said(&format!("ok: {TOLD}")).unwrap();
    }
    std::thread::sleep(Duration::from_secs(7));
    assert_eq!(told(&env), 2, "a finished turn was told to go on again");
}
