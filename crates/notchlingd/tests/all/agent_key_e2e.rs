#![cfg(unix)]

use crate::common::{self, SpawnRetrying};
use notchling_agent::endpoints::{Registry, Saved, FILE};
use notchling_engine::vault::exec;
use notchling_engine::vault::{Kind, VaultEntry};
use notchling_local_api::{
    ops, Allowlist, ApiError, Caller, ErrorCode, Handler, Limits, OpSpec, Server, ServerConfig,
};
use notchling_notchlingd::vault_ops::vault_exec;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SOCKET_ENV: &str = "NL_FAKE_DAEMON_SOCKET";
const URL_ENV: &str = "NL_FAKE_DAEMON_URL";
const KEY: &str = "fake-key-value-0001";
const ENTRY: &str = "agent-local";
const PLAIN: &str = "local-llm";
const REFUSED: &str = "agent-refused";
const HOLD: &str = "wait-for-ever";
const WORK: &str = "run-the-loop";
const CAP: Duration = Duration::from_secs(60);

struct FakeVault {
    url: String,
    log: PathBuf,
}

impl FakeVault {
    fn entry(&self, name: &str) -> Option<VaultEntry> {
        let url = match name {
            ENTRY | REFUSED => None,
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

impl Handler for FakeVault {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        matches!(op, ops::VAULT_FIND | ops::VAULT_USE).then_some(OpSpec::AGENT_ACTS)
    }

    fn call(&self, _: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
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
            json!({"names": args["names"], "command": args["command"]})
        )
        .unwrap();
        let run = vault_exec::run_of(args)?;
        let mut secrets = BTreeMap::new();
        let mut hide = BTreeMap::new();
        for name in args["names"].as_array().unwrap() {
            let name = name.as_str().unwrap();
            if name == REFUSED {
                return Err(
                    ApiError::new(ErrorCode::Forbidden, "The user denied it.".to_string())
                        .with_reason("denied"),
                );
            }
            secrets.insert(variable(name), KEY.to_string());
            hide.insert(KEY.to_string(), format!("[secret:{name}]"));
        }
        let still = notchling_local_api::caller_still_there;
        Ok(exec::run(&run, &secrets, &hide, CAP, &still).to_json())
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

struct Model {
    url: String,
    keys: Arc<Mutex<Vec<String>>>,
    held: Arc<AtomicUsize>,
}

fn model() -> Model {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let keys = Arc::new(Mutex::new(Vec::new()));
    let held = Arc::new(AtomicUsize::new(0));
    let (seen, holds) = (keys.clone(), held.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (seen, holds) = (seen.clone(), holds.clone());
            std::thread::spawn(move || answer(stream, &seen, &holds));
        }
    });
    Model { url, keys, held }
}

fn answer(mut stream: TcpStream, keys: &Mutex<Vec<String>>, held: &AtomicUsize) {
    let _ = stream.set_read_timeout(Some(CAP));
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    let _ = reader.read_line(&mut first);
    let (mut length, mut key) = (0usize, String::new());
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').unwrap_or_default();
        match name.to_lowercase().as_str() {
            "content-length" => length = value.trim().parse().unwrap_or(0),
            "authorization" => key = value.trim().to_string(),
            _ => {}
        }
    }
    let mut body = vec![0u8; length];
    let _ = reader.read_exact(&mut body);
    let asked = String::from_utf8_lossy(&body);
    let (holding, working) = (asked.contains(HOLD), asked.contains(WORK));
    if holding {
        held.fetch_add(1, Ordering::SeqCst);
    }
    keys.lock().unwrap().push(key.clone());
    if holding {
        let _ = reader.read(&mut [0u8; 1]);
        held.fetch_sub(1, Ordering::SeqCst);
        return;
    }
    let (kind, text) = if first.contains("/models") {
        let list = json!({"data": [{"id": "fake-a"}]});
        ("application/json", list.to_string())
    } else if working {
        let call = json!({"index": 0, "id": "call_1", "type": "function", "function": {
            "name": "Bash", "arguments": json!({"command": "./beat.sh"}).to_string()}});
        let call = json!({"choices": [{"index": 0, "delta": {"tool_calls": [call]}}]});
        let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "tool_calls"}]});
        let events = format!("data: {call}\n\ndata: {end}\n\ndata: [DONE]\n\n");
        ("text/event-stream", events)
    } else {
        let said = format!("hello from the model, {key}");
        let words = json!({"choices": [{"index": 0, "delta": {"content": said}}]});
        let end = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]});
        let events = format!("data: {words}\n\ndata: {end}\n\ndata: [DONE]\n\n");
        ("text/event-stream", events)
    };
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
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
        ("refused", Some(REFUSED)),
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
    wait_for(&socket);
    made
}

fn wait_for(socket: &Path) {
    let end = Instant::now() + CAP;
    while std::os::unix::net::UnixStream::connect(socket).is_err() {
        assert!(Instant::now() < end, "the fake daemon never answered");
        std::thread::sleep(Duration::from_millis(20));
    }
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
        (code, out, err)
    }

    fn keys(&self) -> Vec<String> {
        self.model.keys.lock().unwrap().clone()
    }

    fn uses(&self) -> Vec<Value> {
        std::fs::read_to_string(common::socket(&self.root).with_extension("log"))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

#[test]
fn a_prompt_runs_on_an_endpoint_whose_key_is_in_the_vault() {
    let mac = mac("key-p");
    let (code, out, err) = mac.agent(&["-p", "hi", "--endpoint", "local", "--model", "fake-a"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("hello from the model"), "{out}\n{err}");
    assert!(!mac.keys().is_empty());
    assert!(mac.keys().iter().all(|key| *key == format!("Bearer {KEY}")));
    let uses = mac.uses();
    assert_eq!(uses.len(), 1, "{uses:?}");
    assert_eq!(uses[0]["names"], json!([ENTRY]));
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
fn a_refusal_and_a_terminal_session_say_what_to_do() {
    let mac = mac("key-no");
    let (code, _, err) = mac.agent(&["-p", "hi", "--endpoint", "refused", "--model", "fake-a"]);
    assert_eq!(code, 5, "{err}");
    assert!(err.contains("The key for refused"), "{err}");
    assert_eq!(mac.uses().len(), 1);
    let (code, _, err) = mac.agent(&["--endpoint", "local", "--model", "fake-a"]);
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("-p") && err.contains("Chat"), "{err}");
    assert_eq!(mac.uses().len(), 1);
    assert_eq!(mac.keys(), Vec::<String>::new());
}

impl Mac {
    fn start(&self, prompt: &str) -> Child {
        Command::new(env!("CARGO_BIN_EXE_notchling"))
            .arg("agent")
            .arg(&self.folder)
            .args(["-p", prompt, "--endpoint", "local", "--model", "fake-a"])
            .args(["--allow", "Bash"])
            .env("NOTCHLING_DATA_ROOT", &self.root)
            .env("HOME", &self.home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn_retrying()
    }
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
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
fn ctrl_c_ends_the_run_while_it_waits_for_the_model() {
    let mac = mac("key-stop");
    let held = || mac.model.held.load(Ordering::SeqCst);
    let mut command = mac.start(HOLD);
    wait_until("the model was never asked", || held() > 0);
    interrupt(&mut command);
    wait_until("the run went on without its command", || held() == 0);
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
