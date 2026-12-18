use super::{words, Ran, DONE, MESSAGE, STARTED};
use crate::checks::ledger::Ledger;
use crate::delegate::command::{run_with, Context, RecordTo};
use crate::delegate::deps::Deps;
use crate::delegate::options::{Options, Tool};
use crate::delegate::pool::{Pool, PoolAccount};
use crate::delegate::quota::Source;
use crate::delegate::quota_switch::{AccountQuota, AgyFinish, Progress, QuotaSwitch, Report};
use crate::delegate::record;
use crate::delegate::test_support::{rig, Rig};
use crate::delegate::watchdog::{Clock, Watch};
use crate::tools::acp::fake::{FakeHandle, FakeSpawner as AcpFake};
use crate::tools::codex::plan::{ExitInfo, TurnSpec};
use crate::tools::codex::process::{Next, SpawnError, Stream, ToolLine, ToolProcess, ToolSpawner};
use serde_json::{json, Value};
use std::collections::VecDeque;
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

fn watch(clock: &Arc<FakeClock>) -> Watch {
    Watch {
        stall: None,
        clock: clock.clone(),
        tick: Duration::from_millis(2),
    }
}

#[derive(Clone)]
enum Step {
    Say(&'static str),
    Pass(u32),
    Hang,
}

struct Scripted {
    clock: Arc<FakeClock>,
    steps: Vec<Step>,
}

struct ScriptedProcess {
    clock: Arc<FakeClock>,
    steps: Mutex<VecDeque<Step>>,
    stopped: Mutex<bool>,
    changed: Condvar,
}

impl ToolSpawner for Scripted {
    fn spawn(&self, _: &TurnSpec) -> Result<Arc<dyn ToolProcess>, SpawnError> {
        Ok(Arc::new(ScriptedProcess {
            clock: self.clock.clone(),
            steps: Mutex::new(self.steps.iter().cloned().collect()),
            stopped: Mutex::new(false),
            changed: Condvar::new(),
        }))
    }
}

impl ToolProcess for ScriptedProcess {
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
                Some(Step::Hang) => {
                    let stopped = self.stopped.lock().unwrap();
                    let (stopped, _) = self
                        .changed
                        .wait_timeout_while(stopped, Duration::from_secs(20), |s| !*s)
                        .unwrap();
                    assert!(*stopped, "the hung job was never stopped");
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
        vec![Step::Say(STARTED), Step::Pass(11), Step::Hang],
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
    assert_eq!(v["quietSeconds"], 660);
    assert_eq!(v["error"], notchling_locale::delegate::stalled("11"));
    assert!(v.get("timedOut").is_none());
    let records = record::read_all(&rig.root.join("data").join(record::FOLDER));
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].quiet_secs, Some(660));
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
            Step::Pass(15),
            Step::Say(MESSAGE),
            Step::Say(DONE),
        ],
    );
    let ran = go(
        &rig,
        &["codex", "--stall", "20", "--json", "--", "review"],
        &watch(&clock),
        false,
    );
    assert_eq!(ran.code, 0, "{}", ran.out);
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

fn quiet_once(clock: Arc<FakeClock>) -> AcpFake {
    let prompts = Arc::new(AtomicUsize::new(0));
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
                if prompts.fetch_add(1, Ordering::SeqCst) == 0 {
                    clock.advance(MINUTE * 11);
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
            "auto",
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
    assert_eq!(v["quietSeconds"], 660);
    assert_eq!(
        v["warnings"],
        json!([notchling_locale::delegate::stalled_retried(
            "first", "11", "second"
        )])
    );
    assert_eq!(rig.agy.spawned().len(), 2);
    let rows = Ledger::new(&rig.root.join("data")).rows(None);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].fingerprint, "delegate:stalled:agy");
    let example = rows[0].hits[0].example.run.clone().unwrap();
    assert!(example.contains("first"), "{example}");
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
