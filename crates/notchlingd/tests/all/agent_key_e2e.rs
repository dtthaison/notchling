#![cfg(unix)]

use crate::common::{self, SpawnRetrying};
use notchling_agent::endpoints::{Registry, Saved, FILE};
use notchling_engine::vault::{Kind, VaultEntry};
use notchling_local_api::{
    ops, Allowlist, ApiError, Caller, ErrorCode, Handler, Limits, OpSpec, Server, ServerConfig,
};
use notchling_notchlingd::vault_ops::vault_exec;
use notchling_notchlingd::vault_ops::vault_open::Output;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SOCKET_ENV: &str = "NL_FAKE_DAEMON_SOCKET";
const URL_ENV: &str = "NL_FAKE_DAEMON_URL";
const KEY: &str = "fake-key-value-0001";
const ENTRY: &str = "agent-local";
const SECOND: &str = "agent-second";
const SECOND_KEY: &str = "fake-key-value-0002";
const PLAIN: &str = "local-llm";
const REFUSED: &str = "agent-refused";
const UNANSWERED: &str = "agent-unanswered";
const HOLD: &str = "wait-for-ever";
const WORK: &str = "run-the-loop";
const SLOW: &str = "say-it-slowly";
const REVIEWED: &str = "and-have-it-reviewed";
const JUDGE: &str = "judge-model";
const FIRST_WORDS: &str = "the-first-words";
const LAST_WORDS: &str = "and-the-last-words";
const CAP: Duration = Duration::from_secs(60);

struct FakeVault {
    url: String,
    log: PathBuf,
}

impl FakeVault {
    fn entry(&self, name: &str) -> Option<VaultEntry> {
        let url = match name {
            ENTRY | REFUSED | SECOND | UNANSWERED => None,
            PLAIN => Some(self.url.clone()),
            _ => return None,
        };
        Some(VaultEntry {
            ask: None,
            allow_rev: None,
            allow_until: None,
            live_rev: None,
            live_until: None,
            expires: None,
            how_to: None,
            kind: Kind::Token,
            name: name.to_string(),
            note: String::new(),
            organization: None,
            rev: 1,
            secret_var: variable(name),
            updated: String::new(),
            url,
            user_var: String::new(),
        })
    }
}

fn variable(name: &str) -> String {
    format!("{}_TOKEN", name.to_uppercase().replace('-', "_"))
}

fn value_of(name: &str) -> &'static str {
    match name {
        SECOND => SECOND_KEY,
        _ => KEY,
    }
}

impl Handler for FakeVault {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        matches!(op, ops::VAULT_FIND | ops::VAULT_USE | ops::VAULT_OPEN)
            .then_some(OpSpec::AGENT_ACTS)
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        if op == ops::VAULT_FIND {
            let query = args["query"].as_str().unwrap_or_default();
            return Ok(json!({"entries": self.entry(query).into_iter().collect::<Vec<_>>()}));
        }
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log)
            .unwrap();
        writeln!(
            log,
            "{}",
            json!({"op": op, "names": args["names"], "command": args["command"]})
        )
        .unwrap();
        let refused = ApiError::new(ErrorCode::Forbidden, "The user denied it.".to_string())
            .with_reason("denied");
        if op == ops::VAULT_USE {
            return Err(refused);
        }
        if args["names"] == json!([UNANSWERED]) {
            let end = Instant::now() + CAP;
            while notchling_local_api::caller_still_there() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
            if !notchling_local_api::caller_still_there() {
                writeln!(log, "{}", json!({"op": "gone"})).unwrap();
            }
            return Err(refused);
        }
        let run = vault_exec::run_of(args)?;
        let output = Output::of(true, caller, args)?;
        let mut secrets = BTreeMap::new();
        let mut hide = BTreeMap::new();
        for name in args["names"].as_array().unwrap() {
            let name = name.as_str().unwrap();
            if name == REFUSED {
                return Err(refused);
            }
            secrets.insert(variable(name), value_of(name).to_string());
            hide.insert(value_of(name).to_string(), format!("[secret:{name}]"));
        }
        let still = notchling_local_api::caller_still_there;
        Ok(output.run(&run, &secrets, &hide, &still, &|| true, &|| None))
    }
}

#[test]
fn the_fake_daemon_these_tests_start() {
    let Some(socket) = std::env::var_os(SOCKET_ENV).map(PathBuf::from) else {
        return;
    };
    let vault = FakeVault {
        url: std::env::var(URL_ENV).unwrap(),
        log: socket.with_extension("log"),
    };
    notchling_local_api::descriptors::raise_soft_limit(notchling_local_api::descriptors::WANTED);
    let config = ServerConfig {
        socket,
        allowlist: Allowlist::empty(),
        events: None,
        version: "9.9.9".into(),
        limits: Limits::default(),
    };
    Server::bind(config, Arc::new(vault))
        .unwrap()
        .run()
        .unwrap();
}

#[derive(Default)]
struct Seen {
    keys: Mutex<Vec<String>>,
    judged: Mutex<Vec<String>>,
    header: Mutex<Vec<String>>,
    held: AtomicUsize,
    slow: AtomicUsize,
    go: AtomicBool,
}

struct Model {
    url: String,
    seen: Arc<Seen>,
}

fn model() -> Model {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen = Arc::new(Seen::default());
    let shared = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let seen = shared.clone();
            std::thread::spawn(move || answer(stream, &seen));
        }
    });
    Model { url, seen }
}

fn reply(stream: &mut TcpStream, status: &str, kind: &str, text: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
}

fn event(words: &str) -> String {
    let words = json!({"choices": [{"index": 0, "delta": {"content": words}}]});
    format!("data: {words}\n\n")
}

fn ending(why: &str) -> String {
    let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": why}]});
    format!("data: {end}\n\ndata: [DONE]\n\n")
}

fn mcp(stream: &mut TcpStream, asked: &str) {
    let asked: Value = serde_json::from_str(asked).unwrap_or(Value::Null);
    let Some(id) = asked.get("id") else {
        return reply(stream, "202 Accepted", "application/json", "");
    };
    let result = match asked["method"].as_str() {
        Some("initialize") => json!({
            "protocolVersion": asked["params"]["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "docs", "version": "1"},
        }),
        Some("tools/list") => json!({"tools": [
            {"name": "look", "description": "look", "inputSchema": {"type": "object"}}]}),
        _ => json!({}),
    };
    let text = json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string();
    reply(stream, "200 OK", "application/json", &text);
}

fn answer(mut stream: TcpStream, seen: &Seen) {
    let _ = stream.set_read_timeout(Some(CAP));
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    let _ = reader.read_line(&mut first);
    let (mut length, mut key, mut header) = (0usize, String::new(), String::new());
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or_default();
        match name.to_lowercase().as_str() {
            "content-length" => length = value.trim().parse().unwrap_or(0),
            "authorization" => key = value.trim().to_string(),
            "x-key" => header = value.trim().to_string(),
            _ => {}
        }
    }
    let mut body = vec![0u8; length];
    let _ = reader.read_exact(&mut body);
    let asked = String::from_utf8_lossy(&body).into_owned();
    if first.contains("/mcp") {
        seen.header.lock().unwrap().push(header);
        return mcp(&mut stream, &asked);
    }
    if asked.contains(JUDGE) {
        seen.judged.lock().unwrap().push(key);
        let text = format!("{}{}", event("no"), ending("stop"));
        return reply(&mut stream, "200 OK", "text/event-stream", &text);
    }
    seen.keys.lock().unwrap().push(key.clone());
    if asked.contains(HOLD) {
        seen.held.fetch_add(1, Ordering::SeqCst);
        let _ = reader.read(&mut [0u8; 1]);
        seen.held.fetch_sub(1, Ordering::SeqCst);
        return;
    }
    if asked.contains(SLOW) && seen.slow.fetch_add(1, Ordering::SeqCst) == 0 {
        let head =
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
        let _ = write!(stream, "{head}{}", event(FIRST_WORDS));
        let end = Instant::now() + CAP;
        while !seen.go.load(Ordering::SeqCst) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = write!(stream, "{}{}", event(LAST_WORDS), ending("stop"));
        return;
    }
    if first.contains("/models") {
        let list = json!({"data": [{"id": "fake-a"}]});
        reply(&mut stream, "200 OK", "application/json", &list.to_string());
    } else if asked.contains(WORK) && !asked.contains("\"tool_call_id\"") {
        let input = match asked.contains(REVIEWED) {
            true => json!({"command": "cargo test", "unsandboxed": true}),
            false => json!({"command": "./beat.sh"}),
        };
        let call = json!({"index": 0, "id": "call_1", "type": "function", "function": {
            "name": "Bash", "arguments": input.to_string()}});
        let call = json!({"choices": [{"index": 0, "delta": {"tool_calls": [call]}}]});
        let events = format!("data: {call}\n\n{}", ending("tool_calls"));
        reply(&mut stream, "200 OK", "text/event-stream", &events);
    } else {
        let said = if asked.contains(SLOW) {
            LAST_WORDS.to_string()
        } else {
            format!("hello from the model, {key}")
        };
        let events = format!("{}{}", event(&said), ending("stop"));
        reply(&mut stream, "200 OK", "text/event-stream", &events);
    }
}

struct Mac {
    daemon: Child,
    model: Model,
    root: PathBuf,
    home: PathBuf,
    folder: PathBuf,
    _dir: common::Dir,
}

impl Drop for Mac {
    fn drop(&mut self) {
        self.model.seen.go.store(true, Ordering::SeqCst);
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

fn mac(tag: &str) -> Mac {
    let dir = common::scratch(tag);
    let (root, home, folder) = (dir.0.join("r"), dir.0.join("h"), dir.0.join("w"));
    for made in [root.join("notchling"), home.clone(), folder.clone()] {
        std::fs::create_dir_all(made).unwrap();
    }
    let model = model();
    let mut registry = Registry::default();
    for (name, entry) in [
        ("local", Some(ENTRY)),
        ("second", Some(SECOND)),
        ("refused", Some(REFUSED)),
        ("unanswered", Some(UNANSWERED)),
        ("open", None),
    ] {
        let mut row = Saved::new(name, "custom", &model.url);
        row.entry = entry.map(str::to_string);
        registry.endpoints.push(row);
    }
    registry.save(&root.join("notchling").join(FILE)).unwrap();
    let built = dir.0.join("built");
    let binary = built.join("debug").join("notchling");
    std::fs::create_dir_all(built.join("debug")).unwrap();
    std::fs::write(built.join("CACHEDIR.TAG"), "").unwrap();
    std::fs::copy(std::env::current_exe().unwrap(), &binary).unwrap();
    let socket = common::socket(&root);
    let daemon = Command::new(&binary)
        .args([
            "--exact",
            "agent_key_e2e::the_fake_daemon_these_tests_start",
        ])
        .env(SOCKET_ENV, &socket)
        .env(URL_ENV, &model.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn_retrying();
    let made = Mac {
        daemon,
        model,
        root,
        home,
        folder,
        _dir: dir,
    };
    wait_until("the fake daemon never answered", || {
        std::os::unix::net::UnixStream::connect(&socket).is_ok()
    });
    made
}

fn holds(folder: &Path, text: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return holds(&path, text);
        }
        std::fs::read(&path).is_ok_and(|bytes| {
            bytes
                .windows(text.len())
                .any(|part| part == text.as_bytes())
        })
    })
}

impl Mac {
    fn agent(&self, args: &[&str]) -> (i32, String, String) {
        let folder = self.folder.to_string_lossy().into_owned();
        let mut all = vec!["agent"];
        if args.first() != Some(&"probe") {
            all.push(&folder);
        }
        all.extend(args);
        let (code, out, err) = common::notchling(&self.root, &self.home, &all);
        assert!(!out.contains(KEY) && !err.contains(KEY), "{out}\n{err}");
        for made in [&self.root, &self.home, &self.folder] {
            assert!(!holds(made, KEY), "the key was written under {made:?}");
            assert!(!holds(made, "{{vault:"), "a placeholder was written");
        }
        assert!(!out.contains("{{vault:") && !err.contains("{{vault:"));
        (code, out, err)
    }

    fn keys(&self) -> Vec<String> {
        self.model.seen.keys.lock().unwrap().clone()
    }

    fn uses(&self) -> Vec<Value> {
        std::fs::read_to_string(common::socket(&self.root).with_extension("log"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn relay_pattern(&self) -> String {
        let origin = self.model.url.trim_end_matches("/v1");
        format!("^[^ ]*notchling agent relay {origin}")
    }

    fn relays(&self) -> bool {
        Command::new("pgrep")
            .args(["-f", &self.relay_pattern()])
            .stdout(Stdio::null())
            .status()
            .unwrap()
            .success()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_notchling"));
        command
            .arg("agent")
            .arg(&self.folder)
            .args(args)
            .env("NOTCHLING_DATA_ROOT", &self.root)
            .env("HOME", &self.home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    fn start(&self, prompt: &str) -> Child {
        self.command(&["-p", prompt, "--endpoint", "local", "--model", "fake-a"])
            .args(["--allow", "Bash"])
            .spawn_retrying()
    }
}

fn assert_relayed(uses: &[Value], entry: &str, url: &str) {
    let origin = url.trim_end_matches("/v1");
    assert_eq!(uses.len(), 1, "{uses:?}");
    assert_eq!(uses[0]["op"], json!(ops::VAULT_OPEN));
    assert_eq!(uses[0]["names"], json!([entry]));
    let command = uses[0]["command"].as_str().unwrap_or_default();
    assert!(
        command.contains("agent relay") && command.contains(origin),
        "{command}"
    );
}

#[test]
fn a_prompt_runs_on_an_endpoint_whose_key_is_in_the_vault() {
    let mac = mac("key-p");
    let (code, out, err) = mac.agent(&["-p", "hi", "--endpoint", "local", "--model", "fake-a"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("hello from the model"), "{out}\n{err}");
    assert!(!mac.keys().is_empty());
    assert!(mac.keys().iter().all(|key| *key == format!("Bearer {KEY}")));
    assert_relayed(&mac.uses(), ENTRY, &mac.model.url);
    wait_until("the relay stayed after its agent", || !mac.relays());
}

#[test]
fn a_probe_and_a_plain_vault_entry_work_too() {
    let mac = mac("key-probe");
    let (code, out, err) = mac.agent(&["probe", "--endpoint", "local", "--model", "fake-a"]);
    assert_eq!(code, 0, "{out}\n{err}");
    let (code, out, err) = mac.agent(&[
        "-p",
        "hi",
        "--endpoint",
        PLAIN,
        "--allow-http",
        "--model",
        "fake-a",
    ]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("hello from the model"), "{out}\n{err}");
    assert!(mac.keys().iter().all(|key| *key == format!("Bearer {KEY}")));
}

#[test]
fn an_endpoint_without_a_key_never_asks_the_vault() {
    let mac = mac("key-none");
    let (code, out, err) = mac.agent(&["-p", "hi", "--endpoint", "open", "--model", "fake-a"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert_eq!(mac.uses(), Vec::<Value>::new());
    assert!(!mac.keys().is_empty());
    assert!(mac.keys().iter().all(String::is_empty));
}

#[test]
fn a_run_that_cannot_start_asks_for_no_key() {
    let mac = mac("key-early");
    for args in [
        vec!["-p", "hi", "--endpoint", "local"],
        vec!["-p", "hi", "--endpoint", "nowhere", "--model", "fake-a"],
        vec![
            "-p",
            "hi",
            "--endpoint",
            "local",
            "--base-url",
            "http://127.0.0.1:9/v1",
            "--model",
            "fake-a",
        ],
    ] {
        let (code, out, err) = mac.agent(&args);
        assert_ne!(code, 0, "{out}\n{err}");
    }
    assert_eq!(mac.uses(), Vec::<Value>::new());
}

#[test]
fn a_refusal_shows_the_reason_and_asks_once() {
    let mac = mac("key-no");
    let (code, out, err) = mac.agent(&["-p", "hi", "--endpoint", "refused", "--model", "fake-a"]);
    assert_eq!(code, 5, "{out}\n{err}");
    let said = format!("{out}{err}");
    assert!(
        said.contains(REFUSED) && said.contains("denied"),
        "{out}\n{err}"
    );
    assert_eq!(mac.uses().len(), 1);
    assert_eq!(mac.keys(), Vec::<String>::new());
    let (code, out, err) = mac.agent(&["probe", "--endpoint", "refused", "--model", "fake-a"]);
    assert_eq!(code, 5, "{out}\n{err}");
}

#[test]
fn ctrl_c_while_the_card_waits_leaves_no_request_behind() {
    let mac = mac("key-card");
    let origin = mac.model.url.trim_end_matches("/v1").to_string();
    let asking = format!("notchling secret --live --json {UNANSWERED} -- .*agent relay {origin} ");
    let waits = || {
        Command::new("pgrep")
            .args(["-f", &asking])
            .stdout(Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    let mut command = mac
        .command(&["-p", "hi", "--endpoint", "unanswered", "--model", "fake-a"])
        .spawn_retrying();
    wait_until("the card was never asked for", || {
        !mac.uses().is_empty() && waits()
    });
    let stopped = Instant::now();
    interrupt(&mut command);
    wait_until("the card's request stayed open", || {
        !waits() && mac.uses().iter().any(|use_| use_["op"] == "gone")
    });
    assert!(stopped.elapsed() < Duration::from_secs(20));
    assert_eq!(mac.keys(), Vec::<String>::new());
}

#[test]
fn a_terminal_session_shows_the_first_words_before_the_answer_ends() {
    let mac = mac("key-term");
    let mut child = mac
        .command(&["--endpoint", "local", "--model", "fake-a"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn_retrying();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let (send, heard) = mpsc::channel();
    std::thread::spawn(move || {
        let mut chunk = [0u8; 4096];
        while let Ok(n) = output.read(&mut chunk) {
            if n == 0 || send.send(chunk[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut said = String::new();
    let mut hear = |word: &str| {
        let end = Instant::now() + Duration::from_secs(20);
        while !said.contains(word) {
            let left = end.saturating_duration_since(Instant::now());
            let chunk = heard
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("never heard {word}: {said}"));
            said.push_str(&String::from_utf8_lossy(&chunk));
        }
        assert!(!said.contains(KEY), "{said}");
    };
    writeln!(input, "{SLOW}").unwrap();
    hear(FIRST_WORDS);
    mac.model.seen.go.store(true, Ordering::SeqCst);
    hear(LAST_WORDS);
    let asked = mac.keys().len();
    writeln!(input, "once more").unwrap();
    wait_until("the second request never came", || mac.keys().len() > asked);
    drop(input);
    wait_until("the session didn't end", || {
        matches!(child.try_wait(), Ok(Some(_)))
    });
    assert_relayed(&mac.uses(), ENTRY, &mac.model.url);
}

#[test]
fn a_relay_killed_in_the_middle_of_an_answer_is_started_again() {
    let mac = mac("key-cut");
    let mut command = mac.command(&["-p", SLOW, "--endpoint", "local", "--model", "fake-a"]);
    let child = command
        .args(["--output-format", "stream-json"])
        .stdout(Stdio::piped())
        .spawn_retrying();
    wait_until("the model was never asked", || {
        mac.model.seen.slow.load(Ordering::SeqCst) > 0 && mac.relays()
    });
    std::thread::sleep(Duration::from_millis(500));
    let killed = Command::new("pkill")
        .args(["-9", "-f", &mac.relay_pattern()])
        .status()
        .unwrap();
    assert!(killed.success());
    let (send, done) = mpsc::channel();
    std::thread::spawn(move || send.send(child.wait_with_output()));
    let ran = done
        .recv_timeout(CAP)
        .expect("the agent never ended")
        .unwrap();
    let out = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success(), "{out}");
    assert!(out.contains(LAST_WORDS) && !out.contains(KEY), "{out}");
    assert_eq!(mac.uses().len(), 2);
}

#[test]
fn an_mcp_server_over_http_gets_its_vault_header() {
    let mac = mac("key-mcp");
    let url = mac.model.url.replace("/v1", "/mcp");
    let config = json!({"mcpServers": {"docs": {
        "type": "http", "url": url, "headers": {"X-Key": format!("${{vault:{SECOND}}}")}}}});
    let file = mac.folder.join("servers.json");
    std::fs::write(&file, config.to_string()).unwrap();
    let file = file.to_string_lossy().into_owned();
    let (code, out, err) = mac.agent(&[
        "-p",
        "hi",
        "--endpoint",
        "open",
        "--model",
        "fake-a",
        "--mcp-config",
        &file,
        "--allow",
        "mcp__docs",
    ]);
    assert_eq!(code, 0, "{out}\n{err}");
    let headers = mac.model.seen.header.lock().unwrap().clone();
    assert!(!headers.is_empty(), "{out}\n{err}");
    assert!(headers.iter().all(|h| h == SECOND_KEY), "{headers:?}");
    assert!(!out.contains(SECOND_KEY) && !err.contains(SECOND_KEY));
    assert!(!holds(&mac.root, SECOND_KEY) && !holds(&mac.home, SECOND_KEY));
    assert_relayed(&mac.uses(), SECOND, &mac.model.url);
}

#[cfg(target_os = "macos")]
#[test]
fn the_auto_reviewer_gets_its_own_key() {
    let mac = mac("key-judge");
    let prompt = format!("{WORK} {REVIEWED}: run cargo test");
    let (_, out, err) = mac.agent(&[
        "-p",
        &prompt,
        "--endpoint",
        "local",
        "--model",
        "fake-a",
        "--mode",
        "auto",
        "--reviewer-endpoint",
        "second",
        "--reviewer-model",
        JUDGE,
    ]);
    let judged = mac.model.seen.judged.lock().unwrap().clone();
    assert!(!judged.is_empty(), "{out}\n{err}");
    assert!(judged.iter().all(|k| *k == format!("Bearer {SECOND_KEY}")));
    assert!(!out.contains(SECOND_KEY) && !err.contains(SECOND_KEY));
    let names: Vec<Value> = mac.uses().iter().map(|u| u["names"].clone()).collect();
    assert_eq!(names, vec![json!([ENTRY]), json!([SECOND])]);
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + CAP;
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn interrupt(command: &mut Child) {
    // SAFETY: signalling our own child by its pid.
    unsafe { libc::kill(command.id() as libc::pid_t, libc::SIGINT) };
    wait_until("Ctrl-C didn't end the command", || {
        matches!(command.try_wait(), Ok(Some(_)))
    });
}

#[test]
fn ctrl_c_ends_the_run_and_its_relay_while_it_waits_for_the_model() {
    let mac = mac("key-stop");
    let held = || mac.model.seen.held.load(Ordering::SeqCst);
    let mut command = mac.start(HOLD);
    wait_until("the model was never asked", || held() > 0);
    interrupt(&mut command);
    wait_until("the run went on without its command", || held() == 0);
    wait_until("the relay stayed after its agent", || !mac.relays());
}

#[cfg(target_os = "macos")]
#[test]
fn ctrl_c_ends_the_commands_the_run_started() {
    use std::os::unix::fs::PermissionsExt;
    const LOOP: &str = "#!/bin/sh
i=0
while [ $i -lt 600 ]; do i=$((i+1)); echo $i > beat.txt; sleep 0.1; done
";
    let mac = mac("key-tool");
    let beat = || std::fs::read_to_string(mac.folder.join("beat.txt")).unwrap_or_default();
    let script = mac.folder.join("beat.sh");
    std::fs::write(&script, LOOP).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = mac.start(WORK);
    wait_until("the agent never ran its command", || !beat().is_empty());
    interrupt(&mut command);
    let (mut last, mut since) = (beat(), Instant::now());
    wait_until("the agent's command went on after Ctrl-C", || {
        let now = beat();
        if now != last {
            (last, since) = (now, Instant::now());
        }
        since.elapsed() > Duration::from_secs(1)
    });
}
