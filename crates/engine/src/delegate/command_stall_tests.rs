use super::{words, Ran, DONE, MESSAGE, STARTED};
use crate::checks::ledger::Ledger;
use crate::delegate::command::CHECKS_FAILED;
use crate::delegate::command::{run_with, Context, RecordTo};
use crate::delegate::deps::{Deps, Ended, GateAsk, ReviewLoop, Reviewed};
use crate::delegate::options::{Options, Tool};
use crate::delegate::pool::{Pool, PoolAccount};
use crate::delegate::quota::Source;
use crate::delegate::quota_switch::try_gate;
use crate::delegate::quota_switch::{AccountQuota, AgyFinish, Progress, QuotaSwitch, Report};
use crate::delegate::record;
use crate::delegate::test_support::{rig, Rig};
use crate::delegate::watchdog::{Clock, Cpu, Watch};
use crate::tools::acp::fake::{FakeHandle, FakeSpawner as AcpFake};
use crate::tools::codex::plan::{ExitInfo, TurnSpec};
use crate::tools::codex::process::{Next, SpawnError, Stream, ToolLine, ToolProcess, ToolSpawner};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fs::TryLockError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MINUTE: Duration = Duration::from_secs(60);
const MODEL: &str = "gemini-4-carbon";

struct FakeClock(Mutex<Duration>);

impl FakeClock {
    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap() += by;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Duration {
        *self.0.lock().unwrap()
    }
}

fn clock() -> Arc<FakeClock> {
    Arc::new(FakeClock(Mutex::new(Duration::ZERO)))
}

struct FakeCpu(Mutex<Duration>, AtomicUsize);

impl Cpu for FakeCpu {
    fn used(&self, _: &[u32]) -> Option<Duration> {
        self.1.fetch_add(1, Ordering::SeqCst);
        Some(*self.0.lock().unwrap())
    }
}

fn cpu() -> Arc<FakeCpu> {
    Arc::new(FakeCpu(Mutex::new(Duration::ZERO), AtomicUsize::new(0)))
}

fn watch(clock: &Arc<FakeClock>) -> Watch {
    watch_cpu(clock, &cpu())
}

fn watch_cpu(clock: &Arc<FakeClock>, cpu: &Arc<FakeCpu>) -> Watch {
    Watch {
        stall: None,
        clock: clock.clone(),
        tick: Duration::from_millis(2),
        cpu: cpu.clone(),
    }
}

const CMD_STARTED: &str = r#"{"type":"item.started","item":{"id":"item_1","type":"command_execution","command":"cargo test"}}"#;
const CMD_DONE: &str =
    r#"{"type":"item.completed","item":{"id":"item_1","type":"command_execution","exit_code":0}}"#;
const NOT_STOPPED: Duration = Duration::from_millis(300);

#[derive(Clone)]
enum Step {
    Say(&'static str),
    Pass(u32),
    Burn(u64),
    Hang,
    Linger,
    AwaitStop,
}

struct Scripted {
    clock: Arc<FakeClock>,
    cpu: Option<Arc<FakeCpu>>,
    before: u32,
    steps: Vec<Step>,
}

struct ScriptedProcess {
    clock: Arc<FakeClock>,
    cpu: Option<Arc<FakeCpu>>,
    steps: Mutex<VecDeque<Step>>,
    stopped: Mutex<bool>,
    changed: Condvar,
}

impl ToolSpawner for Scripted {
    fn spawn(&self, _: &TurnSpec) -> Result<Arc<dyn ToolProcess>, SpawnError> {
        self.clock.advance(MINUTE * self.before);
        Ok(Arc::new(ScriptedProcess {
            clock: self.clock.clone(),
            cpu: self.cpu.clone(),
            steps: Mutex::new(self.steps.iter().cloned().collect()),
            stopped: Mutex::new(false),
            changed: Condvar::new(),
        }))
    }
}

impl ScriptedProcess {
    fn wait_stop(&self, limit: Duration) -> bool {
        let stopped = self.stopped.lock().unwrap();
        let (stopped, _) = self
            .changed
            .wait_timeout_while(stopped, limit, |s| !*s)
            .unwrap();
        *stopped
    }
}

impl ToolProcess for ScriptedProcess {
    fn pid(&self) -> Option<u32> {
        Some(4242)
    }

    fn next(&self) -> Next {
        loop {
            let step = self.steps.lock().unwrap().pop_front();
            match step {
                Some(Step::Say(text)) => {
                    return Next::Line(ToolLine {
                        stream: Stream::Out,
                        text: text.into(),
                    })
                }
                Some(Step::Pass(minutes)) => self.clock.advance(MINUTE * minutes),
                Some(Step::Burn(secs)) => {
                    if let Some(cpu) = &self.cpu {
                        *cpu.0.lock().unwrap() += Duration::from_secs(secs);
                    }
                }
                Some(Step::Linger) => {
                    if self.wait_stop(NOT_STOPPED) {
                        return Next::Exited(ExitInfo {
                            code: None,
                            signaled: true,
                        });
                    }
                }
                Some(Step::AwaitStop) => {
                    assert!(
                        self.wait_stop(Duration::from_secs(20)),
                        "the quiet job was never stopped"
                    );
                }
                Some(Step::Hang) => {
                    assert!(
                        self.wait_stop(Duration::from_secs(20)),
                        "the hung job was never stopped"
                    );
                    return Next::Exited(ExitInfo {
                        code: None,
                        signaled: true,
                    });
                }
                None => {
                    return Next::Exited(ExitInfo {
                        code: Some(0),
                        signaled: false,
                    })
                }
            }
        }
    }

    fn interrupt(&self) {
        *self.stopped.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

fn codex(rig: &mut Rig, clock: &Arc<FakeClock>, steps: Vec<Step>) {
    rig.deps.codex = Arc::new(Scripted {
        clock: clock.clone(),
        cpu: None,
        before: 0,
        steps,
    });
}

fn go(rig: &Rig, args: &[&str], watch: &Watch, record: bool) -> Ran {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let records = rig.root.join("data").join(record::FOLDER);
    let ctx = Context {
        cwd: &rig.folder,
        home: Some(&rig.root),
        depth: None,
        record: record.then(|| RecordTo {
            dir: &records,
            parent_session: "parent",
            parent_cwd: "/p",
            pid: 4242,
        }),
    };
    let code = run_with(
        &words(args),
        &ctx,
        rig.deps.clone(),
        watch,
        &mut out,
        &mut err,
    );
    Ran {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn json_of(ran: &Ran) -> Value {
    serde_json::from_str(&ran.out).unwrap_or_else(|_| panic!("{} {}", ran.out, ran.err))
}

#[test]
fn a_job_quiet_for_the_stall_time_is_stopped_and_ends_stalled() {
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    codex(
        &mut rig,
        &clock,
        vec![Step::Say(STARTED), Step::Pass(21), Step::Hang],
    );
    let started = Instant::now();
    let ran = go(
        &rig,
        &["codex", "--json", "--", "review"],
        &watch(&clock),
        true,
    );
    assert!(started.elapsed() < Duration::from_secs(15));
    let v = json_of(&ran);
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert_eq!(v["code"], "stalled");
    assert_eq!(v["quietSeconds"], 1260);
    assert_eq!(v["error"], notchling_locale::delegate::stalled("21"));
    assert!(v.get("timedOut").is_none());
    let records = record::read_all(&rig.root.join("data").join(record::FOLDER));
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].quiet_secs, Some(1260));
    assert_eq!(records[0].outcome, Some(record::End::Failed));
    let rows = Ledger::new(&rig.root.join("data")).rows(None);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].fingerprint, "delegate:stalled:codex");
    assert_eq!(
        rows[0].hits[0].example.file.as_deref(),
        Some(rig.folder.to_string_lossy().as_ref())
    );
}

#[test]
fn output_resets_the_stall_timer() {
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    codex(
        &mut rig,
        &clock,
        vec![
            Step::Say(STARTED),
            Step::Pass(6),
            Step::Say(MESSAGE),
            Step::Pass(6),
            Step::Say(DONE),
            Step::Pass(6),
        ],
    );
    let ran = go(
        &rig,
        &["codex", "--json", "--", "review"],
        &watch(&clock),
        true,
    );
    let v = json_of(&ran);
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(v["reply"], "Looks fine.");
    assert!(v.get("code").is_none());
    assert!(v.get("quietSeconds").is_none());
    assert!(Ledger::new(&rig.root.join("data")).rows(None).is_empty());
}

#[test]
fn a_stall_of_zero_minutes_turns_the_watchdog_off() {
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    codex(
        &mut rig,
        &clock,
        vec![
            Step::Say(STARTED),
            Step::Pass(60),
            Step::Say(MESSAGE),
            Step::Say(DONE),
        ],
    );
    let ran = go(
        &rig,
        &["codex", "--stall", "0", "--json", "--", "review"],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(ran.code, 0, "{}", ran.out);
    assert_eq!(v["reply"], "Looks fine.");
}

#[test]
fn a_longer_stall_flag_waits_longer() {
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    codex(
        &mut rig,
        &clock,
        vec![
            Step::Say(STARTED),
            Step::Pass(25),
            Step::Say(MESSAGE),
            Step::Say(DONE),
        ],
    );
    let ran = go(
        &rig,
        &["codex", "--stall", "30", "--json", "--", "review"],
        &watch(&clock),
        false,
    );
    assert_eq!(ran.code, 0, "{}", ran.out);
}

fn ends_well(ran: &Ran) {
    let v = json_of(ran);
    assert_eq!(ran.code, 0, "{} {}", ran.out, ran.err);
    assert_eq!(v["reply"], "Looks fine.");
    assert!(v.get("code").is_none(), "{}", ran.out);
    assert!(v.get("quietSeconds").is_none(), "{}", ran.out);
}

#[test]
fn an_open_tool_call_holds_the_stall_timer_until_its_result() {
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    codex(
        &mut rig,
        &clock,
        vec![
            Step::Say(STARTED),
            Step::Say(CMD_STARTED),
            Step::Pass(45),
            Step::Linger,
            Step::Say(CMD_DONE),
            Step::Say(MESSAGE),
            Step::Say(DONE),
        ],
    );
    let ran = go(
        &rig,
        &["codex", "--json", "--", "review"],
        &watch(&clock),
        true,
    );
    ends_well(&ran);
    assert!(Ledger::new(&rig.root.join("data")).rows(None).is_empty());
}

#[test]
fn cpu_used_by_the_job_holds_the_stall_timer() {
    let clock = clock();
    let cpu = cpu();
    let mut rig = rig(AcpFake::new());
    rig.deps.codex = Arc::new(Scripted {
        clock: clock.clone(),
        cpu: Some(cpu.clone()),
        before: 0,
        steps: vec![
            Step::Say(STARTED),
            Step::Burn(30),
            Step::Pass(25),
            Step::Linger,
            Step::Say(MESSAGE),
            Step::Say(DONE),
        ],
    });
    let ran = go(
        &rig,
        &["codex", "--json", "--", "review"],
        &watch_cpu(&clock, &cpu),
        false,
    );
    ends_well(&ran);
    assert!(cpu.1.load(Ordering::SeqCst) >= 2);
}

#[test]
fn time_before_the_tool_starts_is_not_quiet_time() {
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    rig.deps.codex = Arc::new(Scripted {
        clock: clock.clone(),
        cpu: None,
        before: 45,
        steps: vec![
            Step::Say(STARTED),
            Step::Linger,
            Step::Say(MESSAGE),
            Step::Say(DONE),
        ],
    });
    let ran = go(
        &rig,
        &["codex", "--json", "--", "review"],
        &watch(&clock),
        false,
    );
    ends_well(&ran);
}

#[test]
fn a_job_that_still_ends_with_its_result_after_the_stop_is_not_stalled() {
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    codex(
        &mut rig,
        &clock,
        vec![
            Step::Say(STARTED),
            Step::Pass(25),
            Step::AwaitStop,
            Step::Say(MESSAGE),
            Step::Say(DONE),
        ],
    );
    let ran = go(
        &rig,
        &["codex", "--json", "--", "review"],
        &watch(&clock),
        true,
    );
    ends_well(&ran);
    assert!(Ledger::new(&rig.root.join("data")).rows(None).is_empty());
}

struct Seats {
    dir: std::path::PathBuf,
}

impl QuotaSwitch for Seats {
    fn current(&self, _: Tool, _: Instant) -> Option<AccountQuota> {
        Some(AccountQuota {
            account: "first".into(),
            hits: Vec::new(),
        })
    }

    fn report(&self, _: Tool, _: Report, _: Instant) -> Progress {
        Progress::Ignored
    }

    fn agy_home(&self, account: &str, _: &Options, deps: &mut Deps) -> Result<AgyFinish, String> {
        let home = self.dir.join("agy-delegates").join(account).join("home");
        std::fs::create_dir_all(&home).unwrap();
        deps.agy_home = Some(home);
        Ok(Box::new(|_, _| true))
    }
}

impl Pool for Seats {
    fn accounts(&self, _: Tool, _: Instant) -> Vec<PoolAccount> {
        ["first", "second"]
            .iter()
            .map(|id| PoolAccount {
                id: (*id).into(),
                label: (*id).into(),
                active: *id == "first",
                reachable: true,
                ..PoolAccount::default()
            })
            .collect()
    }
}

#[derive(Default)]
struct Seen {
    gate_dir: Mutex<Option<std::path::PathBuf>>,
    first: Mutex<Option<FakeHandle>>,
    first_killed_before_retry: AtomicBool,
    gate_held_by_retry: AtomicBool,
}

fn quiet_once(clock: Arc<FakeClock>) -> AcpFake {
    quiet_once_seen(clock, Arc::new(Seen::default()))
}

fn quiet_once_seen(clock: Arc<FakeClock>, seen: Arc<Seen>) -> AcpFake {
    let prompts = Arc::new(AtomicUsize::new(0));
    AcpFake::with_responder(Arc::new(move |message: &Value, handle: &FakeHandle| {
        if message["method"] == "initialize" {
            let mut first = seen.first.lock().unwrap();
            if first.is_none() {
                *first = Some(handle.clone());
            } else {
                let killed = first.as_ref().is_some_and(FakeHandle::killed);
                seen.first_killed_before_retry
                    .store(killed, Ordering::SeqCst);
            }
        }
        if message["method"] == "session/prompt" && prompts.load(Ordering::SeqCst) > 0 {
            if let Some(dir) = seen.gate_dir.lock().unwrap().as_ref() {
                let blocked = matches!(
                    try_gate(dir, Tool::Agy, true),
                    Err(TryLockError::WouldBlock)
                );
                seen.gate_held_by_retry.store(blocked, Ordering::SeqCst);
            }
        }
        let id = &message["id"];
        let reply =
            |result: Value| handle.push(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        match message["method"].as_str() {
            Some("initialize" | "session/set_config_option") => reply(json!({})),
            Some("session/new" | "session/load") => {
                reply(json!({"sessionId": "fake", "configOptions": [
                    {"id": "model", "name": "Model", "type": "select", "currentValue": MODEL,
                     "options": [{"value": MODEL, "name": "Carbon"}]}
                ]}))
            }
            Some("session/prompt") => {
                if prompts.fetch_add(1, Ordering::SeqCst) == 0 {
                    clock.advance(MINUTE * 21);
                    return;
                }
                handle.push(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"text": "Looks fine."}}
                }}));
                reply(json!({"stopReason": "end_turn"}));
            }
            _ => {}
        }
    }))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_stalled_job_runs_once_more_on_another_account_and_names_both() {
    let clock = clock();
    let seen = Arc::new(Seen::default());
    let mut rig = rig(quiet_once_seen(clock.clone(), seen.clone()));
    let dir = rig.root.join("quota");
    *seen.gate_dir.lock().unwrap() = Some(dir.clone());
    let seats = Arc::new(Seats { dir: dir.clone() });
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--session",
            "old-session",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        true,
    );
    let v = json_of(&ran);
    assert_eq!(ran.code, 0, "{} {}", ran.out, ran.err);
    assert_eq!(v["reply"], "Looks fine.");
    assert_eq!(v["retriedOn"], "second");
    assert_eq!(v["attemptAccounts"], json!(["first", "second"]));
    assert_eq!(v["quietSeconds"], 1260);
    assert_eq!(
        v["warnings"],
        json!([notchling_locale::delegate::stalled_retried(
            "first", "21", "second"
        )])
    );
    let spawned = rig.agy.spawned();
    assert_eq!(spawned.len(), 2);
    assert!(!spawned[0].requests("session/load").is_empty());
    assert!(spawned[1].requests("session/load").is_empty());
    assert_eq!(spawned[1].requests("session/new").len(), 1);
    let prompt = &spawned[1].requests("session/prompt")[0];
    assert!(prompt.to_string().contains("review"), "{prompt}");
    assert!(seen.first_killed_before_retry.load(Ordering::SeqCst));
    assert!(seen.gate_held_by_retry.load(Ordering::SeqCst));
    let rows = Ledger::new(&rig.root.join("data")).rows(None);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].fingerprint, "delegate:stalled:agy");
    let example = rows[0].hits[0].example.run.clone().unwrap();
    assert!(example.contains("first"), "{example}");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_stalled_job_whose_processes_cant_all_be_stopped_is_not_retried() {
    let clock = clock();
    let fake = quiet_once(clock.clone());
    fake.without_group();
    let mut rig = rig(fake);
    let dir = rig.root.join("quota");
    let seats = Arc::new(Seats { dir: dir.clone() });
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(v["code"], "stalled", "{}", ran.out);
    assert!(v.get("retriedOn").is_none());
    assert_eq!(
        v["warnings"],
        json!([notchling_locale::delegate::stalled_not_retried(
            "first", "21"
        )])
    );
    let spawned = rig.agy.spawned();
    assert_eq!(spawned.len(), 1);
    assert!(spawned[0].killed());
}

struct Queue {
    clock: Arc<FakeClock>,
    runs: Mutex<VecDeque<Vec<Step>>>,
}

impl ToolSpawner for Queue {
    fn spawn(&self, _: &TurnSpec) -> Result<Arc<dyn ToolProcess>, SpawnError> {
        let steps = self.runs.lock().unwrap().pop_front().unwrap_or_default();
        Ok(Arc::new(ScriptedProcess {
            clock: self.clock.clone(),
            cpu: None,
            steps: Mutex::new(steps.into()),
            stopped: Mutex::new(false),
            changed: Condvar::new(),
        }))
    }
}

fn changes_once(rig: &mut Rig) -> Arc<AtomicUsize> {
    let asks = Arc::new(AtomicUsize::new(0));
    let seen = asks.clone();
    rig.deps.review_loop = Some(ReviewLoop {
        gate: Arc::new(
            move |_: &std::path::Path, _: &GateAsk, _: Duration, _: &AtomicBool| {
                if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                    Some(Ended::Changes(Reviewed {
                        by: Some("gpt-6.3-astra".into()),
                        findings: "- a.rs:3 misses a test".into(),
                        summary: "Checks failed: review failed: changes requested".into(),
                    }))
                } else {
                    Some(Ended::Green)
                }
            },
        ),
        state: Arc::new(|_: &std::path::Path| Some("tree".into())),
    });
    asks
}

#[test]
fn a_fix_round_that_goes_quiet_is_stopped_and_the_findings_are_kept() {
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    rig.deps.codex = Arc::new(Queue {
        clock: clock.clone(),
        runs: Mutex::new(VecDeque::from([
            vec![Step::Say(STARTED), Step::Say(MESSAGE), Step::Say(DONE)],
            vec![Step::Say(STARTED), Step::Pass(21), Step::Hang],
        ])),
    });
    let asks = changes_once(&mut rig);
    let started = Instant::now();
    let ran = go(
        &rig,
        &["codex", "--write", "--json", "--", "fix", "it"],
        &watch(&clock),
        true,
    );
    assert!(started.elapsed() < Duration::from_secs(15));
    let v = json_of(&ran);
    assert_eq!(v["code"], CHECKS_FAILED, "{}", ran.out);
    assert_eq!(v["quietSeconds"], 1260);
    assert_eq!(v["review"]["rounds"], 1);
    assert_eq!(v["review"]["findings"], "- a.rs:3 misses a test");
    assert!(v["warnings"]
        .as_array()
        .unwrap()
        .contains(&json!(notchling_locale::delegate::stalled("21"))));
    assert_eq!(asks.load(Ordering::SeqCst), 1);
    let rows = Ledger::new(&rig.root.join("data")).rows(None);
    assert!(
        rows.iter()
            .any(|r| r.fingerprint == "delegate:stalled:codex"),
        "{rows:?}"
    );
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_job_retried_after_a_stall_is_reviewed_but_not_fixed_on_the_active_account() {
    let clock = clock();
    let mut rig = rig(quiet_once(clock.clone()));
    let dir = rig.root.join("quota");
    let seats = Arc::new(Seats { dir: dir.clone() });
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    let asks = changes_once(&mut rig);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--write",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(v["retriedOn"], "second", "{}", ran.out);
    assert_eq!(v["quietSeconds"], 1260);
    assert_eq!(v["code"], CHECKS_FAILED, "{}", ran.out);
    assert_eq!(v["review"]["findings"], "- a.rs:3 misses a test");
    assert_eq!(v["review"]["rounds"], 0);
    assert_eq!(asks.load(Ordering::SeqCst), 1);
    assert_eq!(rig.agy.spawned().len(), 2);
}

fn answers() -> AcpFake {
    AcpFake::with_responder(Arc::new(move |message: &Value, handle: &FakeHandle| {
        let id = &message["id"];
        let reply =
            |result: Value| handle.push(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        match message["method"].as_str() {
            Some("initialize" | "session/set_config_option") => reply(json!({})),
            Some("session/new" | "session/load") => {
                reply(json!({"sessionId": "fake", "configOptions": [
                    {"id": "model", "name": "Model", "type": "select", "currentValue": MODEL,
                     "options": [{"value": MODEL, "name": "Carbon"}]}
                ]}))
            }
            Some("session/prompt") => {
                handle.push(&json!({"jsonrpc": "2.0", "method": "session/update", "params": {
                    "update": {"sessionUpdate": "agent_message_chunk", "content": {"text": "Looks fine."}}
                }}));
                reply(json!({"stopReason": "end_turn"}));
            }
            _ => {}
        }
    }))
}

fn seats_with_active_out(rig: &mut Rig) {
    let dir = rig.root.join("quota");
    let source = Source {
        dir: dir.clone(),
        clock: || 1_800_000_000.0,
    };
    let hit = crate::delegate::quota::detect_at(
        "⚠ Individual quota reached. Please upgrade your subscription… Resets in 4h41m",
        1_800_000_000.0,
    )
    .unwrap();
    crate::delegate::quota::mark_out(&source, Tool::Agy, Some(MODEL), &hit);
    let seats = Arc::new(Seats { dir });
    rig.deps.quota = Some(source);
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_job_on_another_accounts_seat_is_reviewed_but_not_fixed_on_the_active_account() {
    let clock = clock();
    let mut rig = rig(answers());
    seats_with_active_out(&mut rig);
    let asks = changes_once(&mut rig);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--write",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(v["attemptAccounts"], json!(["second"]), "{}", ran.out);
    assert!(v.get("retriedOn").is_none());
    assert_eq!(v["code"], CHECKS_FAILED, "{}", ran.out);
    assert_eq!(v["review"]["findings"], "- a.rs:3 misses a test");
    assert_eq!(v["review"]["rounds"], 0);
    assert!(v["warnings"].as_array().unwrap().contains(&json!(
        notchling_locale::delegate::review_not_fixed_seat("second")
    )));
    assert_eq!(asks.load(Ordering::SeqCst), 1);
    assert_eq!(rig.agy.spawned().len(), 1);
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_stalled_job_is_not_retried_on_an_active_account_out_of_quota() {
    let clock = clock();
    let mut rig = rig(quiet_once(clock.clone()));
    seats_with_active_out(&mut rig);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(v["code"], "stalled", "{}", ran.out);
    assert!(v.get("retriedOn").is_none(), "{}", ran.out);
    assert_eq!(v["attemptAccounts"], json!(["second"]));
    assert_eq!(rig.agy.spawned().len(), 1);
}

struct BrokenSeats(Seats);

impl QuotaSwitch for BrokenSeats {
    fn current(&self, tool: Tool, deadline: Instant) -> Option<AccountQuota> {
        self.0.current(tool, deadline)
    }

    fn report(&self, tool: Tool, report: Report, deadline: Instant) -> Progress {
        self.0.report(tool, report, deadline)
    }

    fn agy_home(&self, _: &str, _: &Options, _: &mut Deps) -> Result<AgyFinish, String> {
        Err("no login".into())
    }
}

impl Pool for BrokenSeats {
    fn accounts(&self, tool: Tool, deadline: Instant) -> Vec<PoolAccount> {
        self.0.accounts(tool, deadline)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn a_stall_retry_whose_seat_cant_be_prepared_keeps_the_quiet_time_and_says_so() {
    let clock = clock();
    let mut rig = rig(quiet_once(clock.clone()));
    let dir = rig.root.join("quota");
    let seats = Arc::new(BrokenSeats(Seats { dir: dir.clone() }));
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "auto",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(ran.code, 1, "{}", ran.out);
    assert!(v.get("retriedOn").is_none(), "{}", ran.out);
    assert_eq!(v["quietSeconds"], 1260, "{}", ran.out);
    assert!(v["warnings"].as_array().unwrap().contains(&json!(
        notchling_locale::delegate::stalled_retry_failed("first", "21")
    )));
    assert_eq!(rig.agy.spawned().len(), 1);
}

#[test]
fn a_stalled_fix_round_is_logged_with_the_jobs_account_and_model() {
    let clock = clock();
    let mut rig = rig(AcpFake::new());
    rig.deps.codex = Arc::new(Queue {
        clock: clock.clone(),
        runs: Mutex::new(VecDeque::from([
            vec![Step::Say(STARTED), Step::Say(MESSAGE), Step::Say(DONE)],
            vec![Step::Say(STARTED), Step::Pass(21), Step::Hang],
        ])),
    });
    let dir = rig.root.join("quota");
    let seats = Arc::new(Seats { dir: dir.clone() });
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    changes_once(&mut rig);
    let ran = go(
        &rig,
        &[
            "codex", "--model", "gpt-test", "--write", "--json", "--", "fix", "it",
        ],
        &watch(&clock),
        true,
    );
    let v = json_of(&ran);
    assert_eq!(v["review"]["rounds"], 1, "{}", ran.out);
    let rows = Ledger::new(&rig.root.join("data")).rows(None);
    let row = rows
        .iter()
        .find(|r| r.fingerprint == "delegate:stalled:codex")
        .unwrap_or_else(|| panic!("{rows:?}"));
    let example = row.hits[0].example.run.clone().unwrap();
    assert!(example.contains("gpt-test, first:"), "{example}");
}

#[test]
fn a_job_on_a_named_account_is_not_retried() {
    let clock = clock();
    let mut rig = rig(quiet_once(clock.clone()));
    let dir = rig.root.join("quota");
    let seats = Arc::new(Seats { dir: dir.clone() });
    rig.deps.quota = Some(Source {
        dir,
        clock: || 1_800_000_000.0,
    });
    rig.deps.quota_switch = Some(seats.clone());
    rig.deps.pool = Some(seats);
    let ran = go(
        &rig,
        &[
            "agy",
            "--model",
            MODEL,
            "--account",
            "first",
            "--json",
            "--",
            "review",
        ],
        &watch(&clock),
        false,
    );
    let v = json_of(&ran);
    assert_eq!(v["code"], "stalled", "{}", ran.out);
    assert!(v.get("retriedOn").is_none());
    assert_eq!(rig.agy.spawned().len(), 1);
}
