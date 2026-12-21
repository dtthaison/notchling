use super::{words, Ran, DONE, MESSAGE, STARTED};
use crate::delegate::command::CHECKS_FAILED;
use crate::delegate::command::{run_with, Context, RecordTo};
use crate::delegate::deps::{Deps, Ended, GateAsk, ReviewLoop, Reviewed};
use crate::delegate::options::{Options, Tool};
use crate::delegate::outcome::Outcome;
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

#[derive(Clone, Debug)]
struct Noted {
    data: std::path::PathBuf,
    folder: String,
    tool: String,
    code: Option<String>,
    model: Option<String>,
    account: Option<String>,
}

static NOTED: Mutex<Vec<Noted>> = Mutex::new(Vec::new());

fn record_note(data: &std::path::Path, outcome: &Outcome, folder: &str, _: &str, _: i64) -> bool {
    if let Ok(mut noted) = NOTED.lock() {
        noted.push(Noted {
            data: data.to_path_buf(),
            folder: folder.to_string(),
            tool: outcome.tool.raw().to_string(),
            code: outcome.code.clone(),
            model: outcome.model.clone(),
            account: outcome.account.clone(),
        });
    }
    true
}

fn noted(data: &std::path::Path) -> Vec<Noted> {
    NOTED
        .lock()
        .map(|noted| noted.iter().filter(|n| n.data == data).cloned().collect())
        .unwrap_or_default()
}

fn stalled_notes(data: &std::path::Path) -> Vec<Noted> {
    noted(data)
        .into_iter()
        .filter(|n| n.code.as_deref() == Some(crate::delegate::watchdog::STALLED))
        .collect()
}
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
    crate::delegate::miss_hook::link(record_note);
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
    let notes = stalled_notes(&rig.root.join("data"));
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].tool, "codex");
    assert_eq!(notes[0].folder, rig.folder.to_string_lossy());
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
    assert!(stalled_notes(&rig.root.join("data")).is_empty());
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
    assert!(stalled_notes(&rig.root.join("data")).is_empty());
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
    assert!(stalled_notes(&rig.root.join("data")).is_empty());
}

#[path = "command_stall_seat_tests.rs"]
mod seats;
