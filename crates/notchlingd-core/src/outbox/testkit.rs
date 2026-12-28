use crate::acting::Acting;
use crate::acting_ops::ActingOps;
use crate::acting_ops_tests::{row, sessions, setup_in, FakeRoom, Setup, PROMPT};
use crate::late_emit::Events;
use crate::outbox_courier::{ClaudeCourier, Clock, Courier, JobFiles};
use crate::outbox_ops::{OutboxOps, SendArgs};
use crate::outbox_postman::{Baseline, Couriers, Postmen, Verifier};
use crate::outbox_verify::{Pause, SafeModes, TranscriptVerifier, Waits};
use notchling_engine::control::{Command, LaunchError, LaunchOutput, Launcher, PtyScript};
use notchling_engine::outbox::{Anchor, OutboxStore, QueuedVerdict, Row, Verdict, Via};
use notchling_engine::reply::keys::ENTER;
use notchling_engine::sessions::fresh::{Ended, Holder, ProcessId, StopId, START_SLACK_MS};
use notchling_engine::sessions::{Agent, Roots};
use notchling_engine::transcript::queue_state::{queue_state_since, QueueState};
use notchling_engine::transcript::sent::Seen;
use notchling_events::{MemorySink, Salt};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const T0: i64 = 1_794_697_060_000;
pub const IDLE: &str = "idle0001";
pub(crate) const RUNS: (u32, Option<i64>) = (100, Some(T0 - 3_600_000));
pub(crate) const BUSY: &str = "abcd1234";

pub(crate) const DRAFT: &[&str] = &[
    "────────────────────────────────────────",
    "❯ my own draft",
    "────────────────────────────────────────",
    "  ? for shortcuts",
];

pub(crate) const DIALOG: &[&str] = &["Do you want to proceed?", " 1. Yes", " 2. No"];

pub(crate) const SWITCH_MODEL: &[&str] = &[
    "────────────────────────────────────────",
    " Switch model?",
    " Your next response will be slower and use more tokens",
    " This conversation is cached for the current model. Switching to Opus 5.5 means the full history gets re-read.",
    " ❯ 1. Yes, switch to Opus 5.5",
    "   2. No, go back",
    " Enter to confirm · Esc to cancel",
];

pub(crate) const NO_BOX: &[&str] = &["Resume a session", "  1. fix-hook"];

thread_local! {
    static CLOCK: RefCell<Option<Arc<AtomicI64>>> = const { RefCell::new(None) };
}

pub fn now_ms() -> i64 {
    let set = CLOCK.with_borrow(|clock| clock.as_ref().map(|clock| clock.load(Ordering::SeqCst)));
    set.unwrap_or_else(notchling_engine::reply::popall::now_ms)
}

pub(crate) fn set_clock_of_this_thread(clock: Option<Arc<AtomicI64>>) {
    CLOCK.set(clock);
}

#[derive(Default)]
pub struct FakeFiles {
    pub rows: Mutex<HashMap<String, Agent>>,
    pub states: Mutex<HashMap<String, String>>,
    pub written: AtomicI64,
    pub stops: Mutex<HashMap<String, i64>>,
    pub statuses: Mutex<HashMap<String, String>>,
    pub restarted: AtomicBool,
    pub queue: Mutex<Option<QueueState>>,
    pub processes: Mutex<HashMap<String, (u32, Option<i64>)>>,
    pub ticks: Mutex<HashMap<u32, u64>>,
    pub unread: AtomicBool,
    pub born: Mutex<HashMap<String, i64>>,
    pub shared_name: AtomicBool,
    pub ended: Mutex<HashMap<String, Ended>>,
    pub slow: Mutex<Option<(Arc<AtomicI64>, i64)>>,
    pub at_holder: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    pub during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl JobFiles for FakeFiles {
    fn row(&self, job: &str) -> Option<Agent> {
        self.rows.lock().unwrap().get(job).cloned()
    }
    fn state(&self, job: &str) -> Option<String> {
        let known = self.rows.lock().unwrap().contains_key(job);
        let state = self.states.lock().unwrap().get(job).cloned();
        state.or_else(|| known.then(String::new))
    }
    fn ended(&self, job: &str) -> Ended {
        if let Some((clock, cost)) = self.slow.lock().unwrap().as_ref() {
            clock.fetch_add(*cost, Ordering::SeqCst);
        }
        let during = self.during.lock().unwrap().take();
        if let Some(during) = during {
            during();
        }
        if let Some(said) = self.ended.lock().unwrap().get(job) {
            return *said;
        }
        let alive = self.processes.lock().unwrap().contains_key(job);
        let state = self.state(job);
        match state.as_deref() {
            Some("stopped") if alive => Ended::Unknown,
            Some("stopped") => Ended::Stopped,
            Some("done") if !alive => Ended::Done,
            Some(_) if !alive => Ended::Vanished,
            _ => Ended::No,
        }
    }
    fn stop_id(&self, job: &str) -> Option<StopId> {
        let states = self.states.lock().unwrap();
        let stopped = states.get(job).is_some_and(|state| state == "stopped");
        let own = self.stops.lock().unwrap().get(job).copied();
        stopped.then(|| StopId::At(own.unwrap_or(self.written.load(Ordering::SeqCst))))
    }
    fn status(&self, job: &str) -> Option<String> {
        self.statuses.lock().unwrap().get(job).cloned()
    }
    fn restarted(&self, _agent: &Agent, _now_ms: i64) -> bool {
        self.restarted.load(Ordering::SeqCst)
    }
    fn queue(&self, transcript: &str, since_ms: Option<i64>) -> Option<QueueState> {
        let set = self.queue.lock().unwrap().clone();
        set.or_else(|| queue_state_since(transcript, since_ms))
    }
    fn holder(&self, job: &str) -> Holder {
        let step = self.at_holder.lock().unwrap().pop();
        if let Some(step) = step {
            step();
        }
        if self.unread.load(Ordering::SeqCst) {
            return Holder::Unread;
        }
        match self.processes.lock().unwrap().get(job) {
            Some((pid, started_ms)) => {
                let ticks = self.ticks.lock().unwrap().get(pid).copied();
                let start = ticks.or(started_ms.and_then(|ms| u64::try_from(ms).ok()));
                Holder::Runs {
                    process: ProcessId { pid: *pid, start },
                    since_ms: started_ms.map(|ms| ms - START_SLACK_MS),
                }
            }
            None => Holder::Gone,
        }
    }
    fn born_ms(&self, path: &str) -> Option<i64> {
        let set = self.born.lock().unwrap().get(path).copied();
        set.or_else(|| crate::outbox_courier::made_ms(path))
    }
    fn shares_name(&self, _agent: &Agent, _path: &str) -> bool {
        self.shared_name.load(Ordering::SeqCst)
    }
}

impl FakeFiles {
    pub(crate) fn born_at(&self, path: &std::path::Path, ms: i64) {
        self.born
            .lock()
            .unwrap()
            .insert(path.to_string_lossy().into_owned(), ms);
    }
    pub(crate) fn set_status(&self, job: &str, status: &str) {
        self.statuses
            .lock()
            .unwrap()
            .insert(job.into(), status.into());
    }
    pub(crate) fn run(&self, job: &str, process: (u32, Option<i64>)) {
        self.processes.lock().unwrap().insert(job.into(), process);
    }
    pub(crate) fn set_state(&self, job: &str, state: &str) {
        let mut processes = self.processes.lock().unwrap();
        let ended = matches!(state, "stopped" | "done" | "failed");
        if ended && processes.get(job) == Some(&RUNS) {
            processes.remove(job);
        }
        drop(processes);
        self.written.fetch_add(1, Ordering::SeqCst);
        self.states.lock().unwrap().insert(job.into(), state.into());
    }
    pub(crate) fn read_as(&self, job: &str, ended: Ended) {
        self.ended.lock().unwrap().insert(job.into(), ended);
    }
    pub(crate) fn reads_take(&self, clock: &Arc<AtomicI64>, ms: i64) {
        *self.slow.lock().unwrap() = Some((clock.clone(), ms));
    }
    pub(crate) fn vanish(&self, job: &str) -> Option<Agent> {
        self.states.lock().unwrap().remove(job);
        self.rows.lock().unwrap().remove(job)
    }
    pub(crate) fn put(&self, job: &str, agent: Agent) {
        self.rows.lock().unwrap().insert(job.into(), agent);
    }
}

pub type Meanwhile = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Jumps {
    clock: Arc<AtomicI64>,
    meanwhile: Meanwhile,
}

impl Waits for Jumps {
    fn next(&mut self, deadline_ms: i64) {
        self.sleep(deadline_ms);
    }
}

impl Pause for Jumps {
    fn watch(&self, _file: &std::path::Path, _any_jsonl: bool) -> Box<dyn Waits + '_> {
        Box::new(self.clone())
    }

    fn sleep(&self, deadline_ms: i64) {
        (self.meanwhile)();
        self.clock.fetch_max(deadline_ms, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub struct Script {
    pub seen: Mutex<Option<Seen>>,
    pub anchor: Mutex<Option<Anchor>>,
    pub waits: Mutex<VecDeque<Verdict>>,
    pub watches: Mutex<VecDeque<QueuedVerdict>>,
    pub next_look: Mutex<Option<i64>>,
    pub asked: AtomicUsize,
    pub watched_at: Mutex<Vec<i64>>,
    pub during_wait: Mutex<Option<Box<dyn Fn() + Send>>>,
    pub late: AtomicBool,
}

impl Verifier for Script {
    fn seen(&self, _row: &Row) -> Baseline {
        self.asked.fetch_add(1, Ordering::SeqCst);
        Baseline {
            seen: self.seen.lock().unwrap().unwrap_or_default(),
            anchor: self.anchor.lock().unwrap().clone(),
        }
    }
    fn wait(&self, _row: &Row, _before: Seen, _entered_ms: i64) -> Verdict {
        self.asked.fetch_add(1, Ordering::SeqCst);
        if let Some(hook) = self.during_wait.lock().unwrap().as_ref() {
            hook();
        }
        self.waits
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Verdict::Sent)
    }
    fn watch(&self, _row: &Row, _before: Seen, now_ms: i64) -> QueuedVerdict {
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.watched_at.lock().unwrap().push(now_ms);
        self.watches
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(QueuedVerdict::Stay)
    }
    fn next_look_ms(&self, _row: &Row) -> Option<i64> {
        *self.next_look.lock().unwrap()
    }
    fn found_late(&self, _row: &Row, _before: Seen) -> bool {
        self.late.load(Ordering::SeqCst)
    }
}

#[derive(Default)]
pub struct Recorder {
    pub runs: Mutex<Vec<Vec<String>>>,
    pub refuses: AtomicBool,
    pub hangs: AtomicBool,
    pub says: Mutex<String>,
    pub during: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    pub claude: Mutex<Option<Arc<dyn Launcher>>>,
}

impl Recorder {
    fn claude(&self) -> Option<Arc<dyn Launcher>> {
        self.claude.lock().unwrap().clone()
    }
}

impl Launcher for Recorder {
    fn run(&self, command: &Command, timeout: Duration) -> Result<LaunchOutput, LaunchError> {
        self.runs.lock().unwrap().push(command.argv.clone());
        let during = self.during.lock().unwrap().take();
        if let Some(during) = during {
            during();
        }
        if let Some(claude) = self.claude() {
            return claude.run(command, timeout);
        }
        if self.hangs.load(Ordering::SeqCst) {
            return Err(LaunchError::Timeout(60));
        }
        let refused = self.refuses.load(Ordering::SeqCst);
        Ok(LaunchOutput {
            code: i32::from(refused),
            output: String::new(),
            stderr: match refused {
                true => match self.says.lock().unwrap().as_str() {
                    "" => "No job to respawn".to_string(),
                    said => said.to_string(),
                },
                false => String::new(),
            },
        })
    }
    fn run_pty(&self, script: &PtyScript) -> Result<bool, LaunchError> {
        match self.claude() {
            Some(claude) => claude.run_pty(script),
            None => Err(LaunchError::Unsupported),
        }
    }
}

pub struct Rig {
    pub postmen: Postmen,
    pub ops: Arc<OutboxOps>,
    pub acting: Arc<ActingOps>,
    pub courier: Arc<ClaudeCourier>,
    pub files: Arc<FakeFiles>,
    pub verifier: Arc<Script>,
    pub clock: Arc<AtomicI64>,
    pub room: Arc<FakeRoom>,
    pub attached: crate::acting_ops_tests::Attaches,
    pub writes: Arc<Mutex<Vec<String>>>,
    pub screen: Arc<Mutex<Vec<String>>>,
    pub deaf: Arc<AtomicBool>,
    pub starting: Arc<std::sync::atomic::AtomicU64>,
    pub human: Arc<Mutex<Vec<(u64, String)>>>,
    pub launched: Arc<Recorder>,
    pub safe: Arc<SafeModes>,
    pub sink: Arc<MemorySink>,
    pub dialog: crate::acting_ops_tests::DialogSlot,
    pub refuse: Arc<AtomicBool>,
    pub(crate) attaching: Arc<Mutex<Option<crate::acting_ops_tests::CloseHook>>>,
    pub(crate) keys: crate::acting_ops_tests::KeyHooks,
}

#[derive(Clone)]
pub(crate) struct Outside {
    pub list: Value,
    pub roots: Roots,
    pub files: Arc<FakeFiles>,
    pub clock: Arc<AtomicI64>,
    pub store: Arc<OutboxStore>,
    pub launcher: Arc<dyn Launcher>,
}

pub(crate) struct Options {
    pub screen: &'static [&'static str],
    pub reply_screen: Option<PathBuf>,
    pub courier: Option<Arc<dyn Courier>>,
    pub roots: Option<Roots>,
    pub outside: Option<Outside>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            screen: PROMPT,
            reply_screen: None,
            courier: None,
            roots: None,
            outside: None,
        }
    }
}

fn agent(list: &Value, id: &str) -> Agent {
    let found = list
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == json!(id))
        .unwrap();
    serde_json::from_value(found.clone()).unwrap()
}

pub fn rig() -> Rig {
    rig_with(Options::default())
}

fn idle_sessions(launcher: Arc<dyn Launcher>) -> Outside {
    let mut list = sessions();
    list.as_array_mut().unwrap().push(row(
        "job-idle2",
        json!({"job": "idle0002"}),
        "completed",
        Some("/tmp/none/idle2.jsonl"),
    ));
    let files = Arc::new(FakeFiles::default());
    let mut idle = agent(&list, "job-idle");
    idle.transcript_path = Some("/tmp/none/idle.jsonl".into());
    files.put(IDLE, idle);
    files.put("idle0002", agent(&list, "job-idle2"));
    files.put(BUSY, agent(&list, "job-a"));
    for job in [IDLE, "idle0002", BUSY] {
        files.run(job, RUNS);
    }
    files.set_status(IDLE, "idle");
    files.set_status("idle0002", "idle");
    files.set_status(BUSY, "busy");
    Outside {
        list,
        roots: Roots {
            main_dir: PathBuf::from("/nonexistent/claude"),
            lanes_file: PathBuf::from("/nonexistent/lanes.json"),
        },
        files,
        clock: Arc::new(AtomicI64::new(T0)),
        store: Arc::new(OutboxStore::in_memory_for_tests()),
        launcher,
    }
}

pub(crate) fn rig_with(options: Options) -> Rig {
    let launched = Arc::new(Recorder::default());
    let Outside {
        list,
        roots,
        files,
        clock,
        store,
        launcher,
    } = options
        .outside
        .unwrap_or_else(|| idle_sessions(launched.clone()));
    let roots = options.roots.unwrap_or(roots);
    let Setup {
        ops,
        room,
        attached,
        writes,
        deaf,
        starting,
        screen,
        human,
        dialog,
        refuse,
        attaching,
        keys,
        ..
    } = setup_in(
        true,
        options.screen,
        list.clone(),
        roots.clone(),
        Some(launcher),
    );
    let ops = match options.reply_screen {
        Some(file) => ops.with_reply_screen_file(file),
        None => ops,
    };
    let sink = Arc::new(MemorySink::new());
    let events = Events::fixed(sink.clone(), Salt([1; 32]));
    let acting = Arc::new(ops.with_events(events.clone()));
    let ticks = clock.clone();
    let now: Clock = Arc::new(move || ticks.load(Ordering::SeqCst));
    let switch = acting.acting_switch();
    let outbox = Arc::new(
        OutboxOps::new(
            store,
            Arc::new(Mutex::new(list)),
            roots,
            switch.clone(),
            room.clone(),
            Some(events),
        )
        .with_clock(now.clone()),
    );
    acting.attach_outbox(outbox.clone());
    let safe = Arc::new(SafeModes::default());
    let courier = Arc::new(ClaudeCourier::with_files(
        acting.clone(),
        files.clone(),
        now.clone(),
        safe.clone(),
    ));
    let verifier = Arc::new(Script::default());
    let claude: Arc<dyn Courier> = options.courier.unwrap_or_else(|| courier.clone());
    let postmen = Postmen::build(
        outbox.clone(),
        Couriers::claude_only(claude),
        verifier.clone(),
        switch,
        now,
    );
    Rig {
        postmen,
        ops: outbox,
        acting,
        courier,
        files,
        verifier,
        clock,
        room,
        attached,
        writes,
        screen,
        deaf,
        starting,
        human,
        launched,
        safe,
        sink,
        dialog,
        refuse,
        attaching,
        keys,
    }
}

impl Rig {
    pub(crate) fn threaded(&self) {
        self.ops.set_wake(self.postmen.waker());
        self.postmen.begin();
    }

    pub(crate) fn send(&self, id: &str, text: &str) -> Row {
        self.send_with(id, text, false)
    }

    pub(crate) fn send_with(&self, id: &str, text: &str, clear_box: bool) -> Row {
        self.ops
            .send(&SendArgs {
                id: id.into(),
                text: text.into(),
                clear_box,
                options: None,
                via: Via::Chat,
            })
            .unwrap()
    }

    pub(crate) fn row(&self, id: &str) -> Option<Row> {
        self.ops.store().get(id).unwrap()
    }

    pub(crate) fn at(&self, ms: i64) -> i64 {
        self.clock.store(ms, Ordering::SeqCst);
        ms
    }

    pub(crate) fn typed(&self) -> String {
        self.writes.lock().unwrap().concat()
    }

    pub(crate) fn returns(&self) -> usize {
        self.writes
            .lock()
            .unwrap()
            .iter()
            .filter(|w| w.as_str() == ENTER)
            .count()
    }

    pub(crate) fn attaches(&self) -> usize {
        self.attached.lock().unwrap().len()
    }

    pub(crate) fn show(&self, lines: &[&str]) {
        *self.screen.lock().unwrap() = lines.iter().map(|l| l.to_string()).collect();
    }

    pub(crate) fn open_dialog_after_a_command(&self, lines: &[&str]) {
        *self.dialog.lock().unwrap() = Some((lines.iter().map(|l| l.to_string()).collect(), false));
    }

    pub fn acting_switch(&self) -> Arc<Acting> {
        self.acting.acting_switch()
    }

    pub fn new_courier(&self) -> Arc<ClaudeCourier> {
        Arc::new(ClaudeCourier::with_files(
            self.acting.clone(),
            self.files.clone(),
            self.now(),
            self.safe.clone(),
        ))
    }

    pub(crate) fn restarted(&self) -> Postmen {
        self.restarted_with(self.new_courier())
    }

    pub(crate) fn restarted_with(&self, courier: Arc<dyn Courier>) -> Postmen {
        Postmen::build(
            self.ops.clone(),
            Couriers::claude_only(courier),
            self.verifier.clone(),
            self.acting.acting_switch(),
            self.now(),
        )
    }

    pub fn transcript_verifier(&self, meanwhile: Meanwhile) -> Arc<TranscriptVerifier> {
        let clock = self.clock.clone();
        Arc::new(TranscriptVerifier::with_parts(
            self.files.clone(),
            self.now(),
            Arc::new(Jumps { clock, meanwhile }),
            self.safe.clone(),
        ))
    }

    pub fn now(&self) -> Clock {
        let ticks = self.clock.clone();
        Arc::new(move || ticks.load(Ordering::SeqCst))
    }
}
