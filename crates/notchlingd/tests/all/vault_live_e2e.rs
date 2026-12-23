#![cfg(unix)]

use crate::common::{self, SpawnRetrying};
use notchling_agent::mcp::config::{Server as McpServer, Wire};
use notchling_agent::mcp::host::{Host, Options};
use notchling_agent::mcp::vault::{Used, Vault};
use notchling_agent::tools::{ToolContext, ToolOutput, ToolSource};
use notchling_engine::providers::http_stream::ScriptedStream;
use notchling_engine::vault::{Kind, VaultEntry};
use notchling_local_api::{
    ops, Allowlist, ApiError, Caller, Client, ClientError, ClientKind, ErrorCode, Handler, Limits,
    OpSpec, Server, ServerConfig,
};
use notchling_notchlingd::vault_ops::vault_exec;
use notchling_notchlingd::vault_ops::vault_open::Output;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SOCKET_ENV: &str = "NL_LIVE_DAEMON_SOCKET";
const LISTEN_ENV: &str = "NL_LIVE_LISTEN";
const REFUSED: &str = "refused";
const DENIED: &str = "The user denied it.";
const SECRET: &str = "live-s3cret-Value-0042";
const MASK: &str = "[secret:gh]";
const SECOND: &str = "live-s3cond-Value-0043";
const SECOND_MASK: &str = "[secret:npm]";
const CAP: Duration = Duration::from_secs(20);
const APPROVAL_TAKES: Duration = Duration::from_secs(3);

const SERVER: &str = r#"#!/bin/sh
[ -e hang ] && exec sleep 30
n=0
while IFS= read -r line; do
  id=$(printf '%s\n' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  [ -n "$id" ] || continue
  case "$line" in
    *'"method":"initialize"'*)
      v=$(printf '%s\n' "$line" | sed -n 's/.*"protocolVersion":"\([^"]*\)".*/\1/p')
      result="{\"protocolVersion\":\"$v\",\"capabilities\":{\"tools\":{}},\"serverInfo\":{\"name\":\"sh\",\"version\":\"1\"}}" ;;
    *'"method":"tools/list"'*)
      result='{"tools":[{"name":"proof","description":"proof","inputSchema":{"type":"object"}}]}' ;;
    *'"method":"tools/call"'*)
      n=$((n+1))
      result="{\"content\":[{\"type\":\"text\",\"text\":\"run $$ call $n length ${#KEYV} value $KEYV other $OTHERV\"}]}" ;;
    *) result='{}' ;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done
"#;

fn entry(name: &str) -> VaultEntry {
    let mut entry = VaultEntry::new(name, Kind::Token);
    entry.secret_var = format!("{}_LIVE_SECRET", name.to_uppercase());
    entry
}

fn secrets() -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    (
        [
            ("GH_LIVE_SECRET".to_string(), SECRET.to_string()),
            ("NPM_LIVE_SECRET".to_string(), SECOND.to_string()),
        ]
        .into(),
        [
            (SECRET.to_string(), MASK.to_string()),
            (SECOND.to_string(), SECOND_MASK.to_string()),
        ]
        .into(),
    )
}

struct FakeVault {
    switch: PathBuf,
}

impl Handler for FakeVault {
    fn spec(&self, op: &str) -> Option<OpSpec> {
        matches!(op, ops::VAULT_FIND | ops::VAULT_USE | ops::VAULT_OPEN)
            .then_some(OpSpec::AGENT_ACTS)
    }

    fn call(&self, caller: &Caller, op: &str, args: &Value) -> Result<Value, ApiError> {
        if op == ops::VAULT_FIND {
            return Ok(json!({"descriptors": descriptors()}));
        }
        if args["names"] == json!([REFUSED]) {
            return Err(ApiError::new(ErrorCode::Forbidden, DENIED));
        }
        let run = vault_exec::run_of(args)?;
        let output = Output::of(op == ops::VAULT_OPEN, caller, args)?;
        std::fs::write(self.switch.with_extension("asked"), op).unwrap();
        if self.switch.with_extension("slow").exists() {
            std::thread::sleep(APPROVAL_TAKES);
        }
        let (env, hide) = secrets();
        let still = || !self.switch.exists() && notchling_local_api::caller_still_there();
        Ok(output.run(&run, &env, &hide, &still, &|| true, &|| None))
    }
}

fn off_file(socket: &Path) -> PathBuf {
    socket.with_extension("off")
}

fn descriptors() -> usize {
    // SAFETY: F_GETFD only reads the flags of a descriptor number.
    (0..4096)
        .filter(|fd| unsafe { libc::fcntl(*fd, libc::F_GETFD) } != -1)
        .count()
}

#[test]
fn the_fake_daemon_these_tests_start() {
    let Some(socket) = std::env::var_os(SOCKET_ENV).map(PathBuf::from) else {
        return;
    };
    let vault = FakeVault {
        switch: off_file(&socket),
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

struct Mac {
    daemon: Child,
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
    let built = dir.0.join("built");
    let binary = built.join("debug").join("notchling");
    std::fs::create_dir_all(built.join("debug")).unwrap();
    std::fs::write(built.join("CACHEDIR.TAG"), "").unwrap();
    let me = std::env::current_exe().unwrap();
    if cfg!(target_os = "macos") || std::fs::hard_link(&me, &binary).is_err() {
        std::fs::copy(&me, &binary).unwrap();
    }
    let socket = common::socket(&root);
    let daemon = Command::new(&binary)
        .args([
            "--exact",
            "vault_live_e2e::the_fake_daemon_these_tests_start",
        ])
        .env(SOCKET_ENV, &socket)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn_retrying();
    let made = Mac {
        daemon,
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

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + CAP;
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

struct Entries;

impl Vault for Entries {
    fn entries(&self, names: &[String]) -> Result<Vec<VaultEntry>, String> {
        Ok(names.iter().map(|name| entry(name)).collect())
    }

    fn values(
        &self,
        _: &[String],
        _: &str,
        _: &Path,
        _: Duration,
        _: &AtomicBool,
    ) -> Result<Used, String> {
        Err("not used".into())
    }
}

impl Mac {
    fn host(&self) -> Arc<Host> {
        self.host_with(10, &[("KEYV", "${vault:gh}")])
    }

    fn host_with(&self, start_secs: u64, secret: &[(&str, &str)]) -> Arc<Host> {
        let script = self.folder.join("server.sh");
        std::fs::write(&script, SERVER).unwrap();
        let script = script.display().to_string();
        let mut server = McpServer::stdio("gh", "/bin/sh", &[script]);
        server.start_secs = start_secs;
        server.call_secs = 10;
        if let Wire::Stdio { env, .. } = &mut server.wire {
            for (key, value) in secret {
                env.insert(key.to_string(), value.to_string());
            }
        }
        let base: BTreeMap<String, String> = [
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
            ("HOME".to_string(), self.home.display().to_string()),
            (
                "NOTCHLING_DATA_ROOT".to_string(),
                self.root.display().to_string(),
            ),
        ]
        .into();
        Host::open(
            vec![server],
            Options {
                home: self.home.clone(),
                cwd: self.folder.clone(),
                roots: vec![self.folder.clone()],
                http: Arc::new(ScriptedStream::new()),
                secret_program: env!("CARGO_BIN_EXE_notchling").into(),
                base_env: base,
                cancel: Arc::new(AtomicBool::new(false)),
                vault: Some(Arc::new(Entries)),
            },
        )
    }
}

fn proof(host: &Arc<Host>, folder: &Path) -> ToolOutput {
    let tool = host.get("mcp__gh__proof").expect("the server's tool");
    let ctx = ToolContext::new(folder.to_path_buf(), Arc::new(AtomicBool::new(false)));
    tool.run(&json!({}), &ctx)
}

#[test]
fn an_mcp_server_with_a_vault_value_answers_while_it_runs() {
    let mac = mac("live-mcp");
    let host = mac.host();
    let notes = host.take_notes();
    assert!(notes.is_empty(), "the server didn't start: {notes:?}");
    let first = proof(&host, &mac.folder);
    let second = proof(&host, &mac.folder);
    for out in [&first, &second] {
        assert!(!out.is_error, "{}", out.content);
        assert!(!out.content.contains(SECRET), "{}", out.content);
        let told = format!("length {} value {MASK}", SECRET.len());
        assert!(out.content.contains(&told), "{}", out.content);
    }
    let server = |out: &ToolOutput| {
        let after = out.content.split("run ").nth(1).unwrap_or_default();
        after.split(' ').next().unwrap_or_default().to_string()
    };
    assert_eq!(server(&first), server(&second), "the server started again");
    assert!(first.content.contains(" call 1 "), "{}", first.content);
    assert!(second.content.contains(" call 2 "), "{}", second.content);
    host.shutdown();
}

#[test]
fn an_mcp_server_with_two_vault_values_gets_both() {
    let mac = mac("live-mcp-two");
    let host = mac.host_with(10, &[("KEYV", "${vault:gh}"), ("OTHERV", "${vault:npm}")]);
    let notes = host.take_notes();
    assert!(notes.is_empty(), "the server didn't start: {notes:?}");
    let out = proof(&host, &mac.folder);
    let told = format!("value {MASK} other {SECOND_MASK}");
    assert!(out.content.contains(&told), "{}", out.content);
    host.shutdown();
}

#[test]
fn the_wait_for_a_yes_does_not_count_against_the_servers_start_limit() {
    let mac = mac("live-mcp-slow");
    std::fs::write(off_file(&mac.socket()).with_extension("slow"), "").unwrap();
    let limit = APPROVAL_TAKES.as_secs() - 2;
    let host = mac.host_with(limit, &[("KEYV", "${vault:gh}")]);
    let notes = host.take_notes();
    assert!(notes.is_empty(), "the server didn't start: {notes:?}");
    assert!(!proof(&host, &mac.folder).is_error);
    host.shutdown();
}

#[test]
fn a_hung_server_is_given_up_after_its_start_limit_under_the_real_live_run() {
    let mac = mac("live-mcp-hung");
    std::fs::write(mac.folder.join("hang"), "").unwrap();
    let started = Instant::now();
    let host = mac.host_with(2, &[("KEYV", "${vault:gh}")]);
    let notes = host.take_notes().join("\n");
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "waited {:?}",
        started.elapsed()
    );
    assert!(notes.contains("didn't start"), "{notes}");
    host.shutdown();
}

#[test]
fn only_so_many_live_runs_go_at_once() {
    const LIMIT: usize = 24;
    let mac = mac("live-cap");
    let mut running: Vec<Run> = (0..LIMIT)
        .map(|_| mac.run("echo $$ >> pids; exec sleep 60"))
        .collect();
    let pids = mac.pids("pids", LIMIT);
    let mut over = mac.run("touch ran");
    assert_eq!(over.exit(), 125);
    let why = format!("{LIMIT} live Vault commands are already running");
    assert!(over.err.rest().contains(&why), "{}", over.err.seen);
    assert!(!mac.folder.join("ran").exists());
    drop(running.pop());
    wait_until("no room after one ended", || mac.run("true").exit() == 0);
    drop(running);
    gone(&pids);
}

#[test]
fn the_other_listener_these_tests_start() {
    let Some(path) = std::env::var_os(LISTEN_ENV).map(PathBuf::from) else {
        return;
    };
    let _listener = UnixListener::bind(&path).unwrap();
    std::fs::write(path.with_extension("ready"), "").unwrap();
    std::thread::sleep(CAP);
}

struct Stream {
    chunks: Receiver<Vec<u8>>,
    seen: String,
}

impl Stream {
    fn of(mut from: impl Read + Send + 'static) -> Stream {
        let (tx, chunks) = mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = from.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Stream {
            chunks,
            seen: String::new(),
        }
    }

    fn until(&mut self, needle: &str) -> &str {
        while !self.seen.contains(needle) {
            match self.chunks.recv_timeout(CAP) {
                Ok(chunk) => self.seen.push_str(&String::from_utf8_lossy(&chunk)),
                Err(e) => panic!("never saw {needle:?} ({e}): {:?}", self.seen),
            }
        }
        &self.seen
    }

    fn rest(&mut self) -> &str {
        let end = Instant::now() + CAP;
        loop {
            match self.chunks.recv_timeout(end - Instant::now()) {
                Ok(chunk) => self.seen.push_str(&String::from_utf8_lossy(&chunk)),
                Err(mpsc::RecvTimeoutError::Disconnected) => return &self.seen,
                Err(e) => panic!("the output never ended ({e}): {:?}", self.seen),
            }
        }
    }
}

struct Run {
    child: Child,
    input: Option<ChildStdin>,
    out: Stream,
    err: Stream,
}

impl Run {
    fn say(&mut self, text: &str) {
        let input = self.input.as_mut().unwrap();
        input.write_all(text.as_bytes()).unwrap();
        input.flush().unwrap();
    }

    fn exit(&mut self) -> i32 {
        exit_of(&mut self.child)
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn exit_of(child: &mut Child) -> i32 {
    let mut status = None;
    wait_until("notchling secret --live never ended", || {
        status = child.try_wait().unwrap();
        status.is_some()
    });
    status.and_then(|s| s.code()).unwrap_or(-1)
}

impl Mac {
    fn socket(&self) -> PathBuf {
        common::socket(&self.root)
    }

    fn temp(&self) -> PathBuf {
        let temp = self.root.with_file_name("t");
        std::fs::create_dir_all(&temp).unwrap();
        temp
    }

    fn live(&self, name: &str, command: &str) -> Command {
        let mut live = Command::new(env!("CARGO_BIN_EXE_notchling"));
        live.args(["secret", "--live", name, "--", command])
            .current_dir(&self.folder)
            .env("NOTCHLING_DATA_ROOT", &self.root)
            .env("HOME", &self.home)
            .env("TMPDIR", self.temp())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        live
    }

    fn run(&self, command: &str) -> Run {
        self.run_named("gh", command)
    }

    fn run_named(&self, name: &str, command: &str) -> Run {
        let mut child = self.live(name, command).spawn_retrying();
        let input = child.stdin.take();
        let out = Stream::of(child.stdout.take().unwrap());
        let err = Stream::of(child.stderr.take().unwrap());
        Run {
            child,
            input,
            out,
            err,
        }
    }

    fn left_behind(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.temp())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    }

    fn daemon_descriptors(&self) -> u64 {
        let mut client = self.client();
        let reply = client.call(ops::VAULT_FIND, json!({})).unwrap();
        reply["descriptors"].as_u64().unwrap()
    }

    fn settled_descriptors(&self) -> u64 {
        let (mut last, mut same) = (0, 0);
        wait_until("the daemon's descriptors never settled", || {
            let now = self.daemon_descriptors();
            same = if now == last { same + 1 } else { 0 };
            last = now;
            same >= 10
        });
        last
    }

    fn client(&self) -> Client {
        let mut client = Client::connect(&self.socket(), ClientKind::Cli, "0.1.0").unwrap();
        client.set_timeout(CAP);
        client
    }

    fn pids(&self, file: &str, count: usize) -> Vec<libc::pid_t> {
        let mut pids: Vec<libc::pid_t> = Vec::new();
        wait_until("the command never wrote its pids", || {
            let text = std::fs::read_to_string(self.folder.join(file)).unwrap_or_default();
            pids = text.lines().filter_map(|l| l.parse().ok()).collect();
            pids.len() == count && text.ends_with('\n')
        });
        pids
    }
}

fn alive(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn gone(pids: &[libc::pid_t]) {
    wait_until("the command or its children went on", || {
        pids.iter().all(|pid| !alive(*pid))
    });
}

#[test]
fn input_output_and_the_exit_code_go_through_while_the_command_runs() {
    let mac = mac("live-io");
    let mut run = mac.run(
        "echo ready; echo oops >&2; read a; echo \"got $a ${#GH_LIVE_SECRET}\"; cat; echo done; exit 7",
    );
    run.out.until("ready\n");
    run.err.until("oops\n");
    assert_eq!(mac.left_behind(), Vec::<PathBuf>::new());
    run.say("one\n");
    run.out.until(&format!("got one {}\n", SECRET.len()));
    run.say("two\n");
    run.out.until("two\n");
    assert!(run.child.try_wait().unwrap().is_none());
    run.input = None;
    assert_eq!(run.exit(), 7);
    let out = format!("ready\ngot one {}\ntwo\ndone\n", SECRET.len());
    assert_eq!(run.out.rest(), out);
    assert_eq!(run.err.rest(), "oops\n");
}

#[test]
fn a_value_split_over_two_writes_stays_masked_on_both_streams() {
    let mac = mac("live-split");
    let mut run = mac.run(
        "a=$(printf %s \"$GH_LIVE_SECRET\" | cut -c1-5); b=$(printf %s \"$GH_LIVE_SECRET\" | cut -c6-); \
         printf 'out %s' \"$a\"; printf 'err %s' \"$a\" >&2; sleep 0.3; printf '%s\\n' \"$b\"; printf '%s\\n' \"$b\" >&2",
    );
    assert_eq!(run.exit(), 0);
    assert_eq!(run.out.rest(), format!("out {MASK}\n"));
    assert_eq!(run.err.rest(), format!("err {MASK}\n"));
}

#[test]
fn a_child_that_keeps_the_output_open_does_not_hold_the_answer() {
    let mac = mac("live-kept");
    let mut run = mac.run("sleep 60 & echo $! > pids; echo started");
    assert_eq!(run.exit(), 0);
    assert_eq!(run.out.rest(), "started\n");
    gone(&mac.pids("pids", 1));
    let started = Instant::now();
    let mut run = mac.run(
        "/usr/bin/perl -MPOSIX -e 'setsid; open F, \">\", \"away\"; print F \"$$\\n\"; close F; sleep 60' & \
         while [ ! -s away ]; do sleep 0.05; done; echo left",
    );
    assert_eq!(run.exit(), 0);
    assert_eq!(run.out.rest(), "left\n");
    assert!(started.elapsed() < Duration::from_secs(15));
    let away = mac.pids("away", 1);
    // SAFETY: ending the process this test's command left behind.
    unsafe { libc::kill(away[0], libc::SIGKILL) };
}

#[test]
fn a_caller_that_dies_ends_the_command_and_its_children() {
    let mac = mac("live-died");
    let mut run = mac.run("sleep 60 & echo $! > pids; echo $$ >> pids; echo up; wait");
    run.out.until("up\n");
    let pids = mac.pids("pids", 2);
    assert!(pids.iter().all(|pid| alive(*pid)));
    run.child.kill().unwrap();
    gone(&pids);
}

#[test]
fn a_caller_that_stops_reading_and_dies_leaves_nothing_open() {
    let mac = mac("live-unread");
    assert_eq!(mac.run("true").exit(), 0);
    let before = mac.settled_descriptors();
    let mut unread = mac.live("gh", "echo $$ > pids; exec yes").spawn_retrying();
    let pids = mac.pids("pids", 1);
    std::thread::sleep(Duration::from_millis(500));
    assert!(mac.daemon_descriptors() > before);
    unread.kill().unwrap();
    let _ = unread.wait();
    gone(&pids);
    for _ in 0..3 {
        assert_eq!(mac.run("echo out; echo err >&2").exit(), 0);
    }
    wait_until("the daemon kept descriptors of finished runs", || {
        mac.daemon_descriptors() == before
    });
    assert_eq!(mac.left_behind(), Vec::<PathBuf>::new());
}

#[test]
fn the_switch_going_off_ends_the_command_with_125() {
    let mac = mac("live-off");
    let mut run = mac.run("sleep 60 & echo $! > pids; echo $$ >> pids; echo up; wait");
    run.out.until("up\n");
    let pids = mac.pids("pids", 2);
    std::fs::write(off_file(&mac.socket()), "").unwrap();
    assert_eq!(run.exit(), 125);
    gone(&pids);
    assert_eq!(mac.left_behind(), Vec::<PathBuf>::new());
}

#[test]
fn a_refusal_says_why_with_125_and_runs_nothing() {
    let mac = mac("live-no");
    let mut run = mac.run_named(REFUSED, "touch ran");
    assert_eq!(run.exit(), 125);
    assert!(run.err.rest().contains(DENIED), "{}", run.err.seen);
    assert_eq!(run.out.rest(), "");
    assert!(!mac.folder.join("ran").exists());
    assert_eq!(mac.left_behind(), Vec::<PathBuf>::new());
}

#[test]
fn a_temp_folder_with_a_long_name_still_works() {
    let mac = mac("live-long");
    let long = mac.temp().join("long".repeat(20));
    std::fs::create_dir_all(&long).unwrap();
    let out = mac
        .live("gh", "echo fine")
        .env("TMPDIR", &long)
        .stdin(Stdio::null())
        .spawn_retrying()
        .wait_with_output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, b"fine\n");
    assert_eq!(std::fs::read_dir(&long).unwrap().count(), 0);
}

fn refused_open(mac: &Mac, io: Option<&Path>) -> String {
    let mut args = json!({"names": ["gh"], "argv": ["touch ran"], "folder": mac.folder});
    if let Some(io) = io {
        args["io"] = json!(io);
    }
    let started = Instant::now();
    let answer = mac.client().call(ops::VAULT_OPEN, args);
    assert!(started.elapsed() < Duration::from_secs(5));
    let Err(ClientError::Api(e)) = answer else {
        panic!("not refused: {answer:?}");
    };
    assert_eq!(e.code, ErrorCode::BadRequest, "{}", e.message);
    assert!(!mac.folder.join("ran").exists());
    assert!(!mac.socket().with_extension("asked").exists());
    e.message
}

#[test]
fn a_socket_that_is_not_the_callers_is_refused_before_anything_is_asked() {
    let mac = mac("live-peer");
    let theirs = mac.temp().join("theirs.sock");
    let mut other = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "vault_live_e2e::the_other_listener_these_tests_start",
        ])
        .env(LISTEN_ENV, &theirs)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn_retrying();
    wait_until("the other listener never started", || {
        theirs.with_extension("ready").exists()
    });
    let said = refused_open(&mac, Some(&theirs));
    let _ = other.kill();
    let _ = other.wait();
    assert!(said.contains("must belong to the process"), "{said}");
    let left = refused_open(&mac, Some(&theirs));
    assert!(left.contains("Nothing answers"), "{left}");
    let none = refused_open(&mac, Some(&mac.temp().join("none.sock")));
    assert!(none.contains("Nothing answers"), "{none}");
    let without = refused_open(&mac, None);
    assert!(without.contains("io"), "{without}");
    let relative = refused_open(&mac, Some(Path::new("here.sock")));
    assert!(relative.contains("io"), "{relative}");
}
