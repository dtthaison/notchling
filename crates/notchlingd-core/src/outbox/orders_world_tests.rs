use super::book::{words_in, Book, Rule};
use super::users::Deed;
use crate::acting_ops_tests::{row, KeyHook, PROMPT};
use crate::outbox_postman::{Couriers, Postmen};
use crate::outbox_testkit::{
    rig_with, set_clock_of_this_thread, FakeFiles, Options, Outside, Rig, DIALOG, DRAFT, NO_BOX, T0,
};
use crate::outbox_verify::{Pause, TranscriptVerifier, Waits};
use notchling_engine::bridge::net::files::iso8601;
use notchling_engine::contract::claude::job_command::{self, JobCommand};
use notchling_engine::control::{Command, LaunchError, LaunchOutput, Launcher, PtyScript};
use notchling_engine::outbox::OutboxStore;
use notchling_engine::reply::fake::RULE;
use notchling_engine::reply::keys::{clear_input, ENTER, PASTE_END, PASTE_START};
use notchling_engine::sessions::{AgentGroup, Roots};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub(super) const JOBS: [&str; 2] = ["11aa22bb", "33cc44dd"];
pub(super) const ROWS: [&str; 2] = ["job-one", "job-two"];
pub(super) const SERVICE_MS: i64 = 20_000;
pub(super) const NEVER_UP_MS: u64 = 10_000_000;
const RECORD_MS: i64 = 8_000;
const COMMAND_MS: i64 = 800;
const HUNG_MS: i64 = 60_000;
const CANT_WAKE: &[&str] = &[
    "Waking session 5de74ffd…",
    "Couldn't wake 5de74ffd — No conversation",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Moment {
    Looks,
    Wakes,
    Attaches,
    Pastes,
    Enters,
    Typed,
    Proves,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wake {
    Works,
    OnlyByAttach,
    Refused,
    Hangs,
    HangsButStarts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Door {
    Open,
    Shut,
    NoBox,
    NeverUp,
    IgnoresEnter,
    Dialog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Record {
    Now,
    Late,
    Never,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    Notchling,
    User,
    Service,
}

pub(super) struct Crash;

pub(super) struct Life {
    path: PathBuf,
    pid: u32,
    started_ms: i64,
    epoch: u64,
    written_ms: i64,
    files: [String; 2],
    pub(super) runs: bool,
    state: &'static str,
    pub(super) busy: bool,
    ends_ms: Option<i64>,
    turn_ms: i64,
    queue: Vec<String>,
    boxed: String,
    cut_off: bool,
    pub(super) stopped: bool,
    pub(super) resumed: bool,
    pub(super) pressed: HashSet<String>,
    service_ms: Option<i64>,
    record_ms: Option<i64>,
    pub(super) record: Record,
    late_ms: i64,
    unwritten: VecDeque<(i64, String)>,
    pub(super) wake: Wake,
    pub(super) door: Door,
}

pub(super) struct Daemon {
    pub(super) r: Rig,
    pub(super) postmen: Postmen,
}

pub(super) struct Armed {
    pub(super) at: Moment,
    pub(super) skip: u8,
    pub(super) deed: Deed,
}

pub(super) struct Shared {
    pub(super) clock: Arc<AtomicI64>,
    pub(super) store: Arc<OutboxStore>,
    pub(super) lives: Mutex<[Life; 2]>,
    pub(super) book: Mutex<Book>,
    pub(super) armed: Mutex<Vec<Armed>>,
    pub(super) on: AtomicUsize,
    pub(super) quits: AtomicBool,
    pub(super) woken: Mutex<[bool; 2]>,
    pub(super) stops_next: Mutex<Vec<usize>>,
    pub(super) presses: Mutex<Option<String>>,
    pub(super) twice: AtomicBool,
    pub(super) taking: AtomicBool,
    asks: Mutex<Option<String>>,
    pub(super) own: Mutex<HashMap<String, String>>,
    daemon: Mutex<Option<Arc<Daemon>>>,
    files: Arc<FakeFiles>,
    roots: Roots,
    dir: PathBuf,
}

pub(super) fn append(path: &Path, line: &str) {
    use std::io::Write as _;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

fn box_lines(text: &str) -> Vec<String> {
    let mut lines = vec![RULE.to_string()];
    for (n, line) in text.split('\n').enumerate() {
        lines.push(match n {
            0 => format!("❯ {line}"),
            _ => format!("  {line}"),
        });
    }
    lines.extend([RULE.to_string(), "  ? for shortcuts".to_string()]);
    lines
}

fn draft() -> String {
    DRAFT[1].trim_start_matches("❯ ").to_string()
}

impl Life {
    fn new(dir: &Path, n: usize) -> Life {
        let path = dir.join(format!("{n}{n}c2a9e1-3b7d-4e21-9a0c-5d8e7f6a1b2c.jsonl"));
        append(&path, &json!({"type": "mode"}).to_string());
        Life {
            path,
            pid: 1_000 * (n as u32 + 1),
            started_ms: T0 - 3_600_000,
            epoch: 0,
            written_ms: T0 - 60_000,
            files: Default::default(),
            runs: true,
            state: "done",
            busy: false,
            ends_ms: None,
            turn_ms: 4_000,
            queue: Vec::new(),
            boxed: String::new(),
            cut_off: false,
            stopped: false,
            resumed: false,
            pressed: HashSet::new(),
            service_ms: None,
            record_ms: None,
            record: Record::Now,
            late_ms: 0,
            unwritten: VecDeque::new(),
            wake: Wake::Works,
            door: Door::Open,
        }
    }

    fn due(&self) -> Option<i64> {
        let ends = self.ends_ms.filter(|_| self.runs && self.busy);
        let written = self.unwritten.front().map(|(at, _)| *at);
        [ends, written, self.service_ms, self.record_ms]
            .into_iter()
            .flatten()
            .min()
    }

    fn ends(&mut self) {
        for (_, line) in std::mem::take(&mut self.unwritten) {
            append(&self.path, &line);
        }
        self.runs = false;
        self.epoch += 1;
        self.queue.clear();
        self.boxed.clear();
        self.cut_off = std::mem::take(&mut self.busy);
        self.ends_ms = None;
        self.service_ms = None;
        self.record_ms = None;
    }

    fn screen(&self) -> Vec<String> {
        let shown = |lines: &[&str]| lines.iter().map(|l| l.to_string()).collect();
        match (self.runs, self.door) {
            (false, _) => shown(CANT_WAKE),
            (true, Door::NoBox) => shown(NO_BOX),
            (true, _) => box_lines(&self.boxed),
        }
    }
}

impl Shared {
    pub(super) fn new(dir: PathBuf) -> Arc<Shared> {
        let main_dir = dir.join("claude");
        for job in JOBS {
            std::fs::create_dir_all(main_dir.join("jobs").join(job)).unwrap();
        }
        std::fs::create_dir_all(main_dir.join("sessions")).unwrap();
        let clock = Arc::new(AtomicI64::new(T0));
        set_clock_of_this_thread(Some(clock.clone()));
        let shared = Arc::new(Shared {
            clock,
            store: Arc::new(OutboxStore::in_memory_for_tests()),
            lives: Mutex::new([0, 1].map(|n| Life::new(&dir, n))),
            book: Mutex::default(),
            armed: Mutex::default(),
            on: AtomicUsize::new(0),
            quits: AtomicBool::new(false),
            woken: Mutex::default(),
            stops_next: Mutex::default(),
            presses: Mutex::default(),
            twice: AtomicBool::new(false),
            taking: AtomicBool::new(false),
            asks: Mutex::default(),
            own: Mutex::default(),
            daemon: Mutex::new(None),
            files: Arc::new(FakeFiles::default()),
            roots: Roots {
                main_dir,
                lanes_file: dir.join("lanes.json"),
            },
            dir,
        });
        shared.files.restarted.store(true, Ordering::SeqCst);
        for (n, job) in JOBS.iter().enumerate() {
            let agent = serde_json::from_value(shared.listed(n)).unwrap();
            shared.files.put(job, agent);
            shared.with(n, |_| ());
        }
        shared
    }

    fn listed(&self, n: usize) -> Value {
        let path = self.lives.lock().unwrap()[n].path.clone();
        let mut listed = row(
            ROWS[n],
            json!({"job": JOBS[n]}),
            "completed",
            Some(&path.to_string_lossy()),
        );
        listed["configDir"] = Value::Null;
        listed
    }

    pub(super) fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    pub(super) fn daemon(&self) -> Arc<Daemon> {
        self.daemon.lock().unwrap().clone().unwrap()
    }

    pub(super) fn drops_the_daemon(&self) {
        let old = self.daemon.lock().unwrap().take();
        *self.files.during.lock().unwrap() = None;
        drop(old);
    }

    pub(super) fn starts_a_daemon(self: &Arc<Self>) {
        self.drops_the_daemon();
        let list = json!([self.listed(0), self.listed(1)]);
        let r = rig_with(Options {
            screen: PROMPT,
            outside: Some(Outside {
                list,
                roots: self.roots.clone(),
                files: self.files.clone(),
                clock: self.clock.clone(),
                store: self.store.clone(),
                launcher: Arc::new(Claude(self.clone())),
            }),
            ..Options::default()
        });
        let courier = r.courier.clone();
        let verifier = Arc::new(TranscriptVerifier::with_parts(
            self.files.clone(),
            r.now(),
            Arc::new(Passing(self.clone())),
            r.safe.clone(),
        ));
        r.ops.load(self.now());
        let postmen = Postmen::build(
            r.ops.clone(),
            Couriers::claude_only(courier.clone()),
            verifier,
            r.acting_switch(),
            r.now(),
        );
        let world = self.clone();
        r.ops.set_wake(Arc::new(move |session| {
            if let Some(n) = JOBS.iter().position(|job| *job == session) {
                world.woken.lock().unwrap()[n] = true;
            }
        }));
        let (world, resumes) = (self.clone(), courier);
        r.ops.set_resume(Arc::new(move |row, press| {
            world.user_resumes(row, press, &resumes)
        }));
        let world = self.clone();
        *r.attaching.lock().unwrap() = Some(Arc::new(move || world.is_attached()));
        let world = self.clone();
        *r.keys.lock().unwrap() = Some(Arc::new(move |job| world.hears(job)));
        *self.woken.lock().unwrap() = [true, true];
        let daemon = Daemon { r, postmen };
        *self.daemon.lock().unwrap() = Some(Arc::new(daemon));
    }

    fn shows(&self, n: usize, life: &mut Life) {
        let (job, files) = (JOBS[n], &self.files);
        files
            .states
            .lock()
            .unwrap()
            .insert(job.into(), life.state.into());
        let status = match (life.door, life.busy) {
            (Door::Dialog, _) => "waiting",
            (_, true) => "busy",
            (_, false) => "idle",
        };
        let main = &self.roots.main_dir;
        let session = main.join("sessions").join(format!("{n}.json"));
        let mut live = String::new();
        if life.runs {
            files.run(job, (life.pid, Some(life.started_ms)));
            files.set_status(job, status);
            live = json!({"pid": std::process::id(), "jobId": job, "status": status,
                "sessionId": life.path.file_stem().unwrap().to_string_lossy()})
            .to_string();
        } else {
            files.processes.lock().unwrap().remove(job);
            files.statuses.lock().unwrap().remove(job);
        }
        if let Some(agent) = files.rows.lock().unwrap().get_mut(job) {
            agent.group = match life.busy {
                true => AgentGroup::Working,
                false => AgentGroup::Completed,
            };
        }
        let state = json!({"state": life.state, "name": "n", "cwd": main.join("demo").to_string_lossy(),
            "sessionId": life.path.file_stem().unwrap().to_string_lossy(),
            "linkScanPath": life.path.to_string_lossy(), "updatedAt": iso8601(life.written_ms),
            "inFlight": {"tasks": 0, "queued": 0}});
        let file = main.join("jobs").join(job).join("state.json");
        let written = [live, state.to_string()];
        for (path, at) in [(session, 0), (file, 1)] {
            if life.files[at] == written[at] {
                continue;
            }
            match written[at].is_empty() {
                true => std::fs::remove_file(path).unwrap(),
                false => std::fs::write(path, &written[at]).unwrap(),
            }
        }
        life.files = written;
    }

    pub(super) fn with<T>(&self, n: usize, then: impl FnOnce(&mut Life) -> T) -> T {
        let mut lives = self.lives.lock().unwrap();
        let done = then(&mut lives[n]);
        self.shows(n, &mut lives[n]);
        done
    }

    fn line(&self, life: &mut Life, mut line: Value) {
        line["timestamp"] = json!(iso8601(self.now()));
        line["sessionId"] = json!("s-1");
        if life.late_ms == 0 && life.unwritten.is_empty() {
            return append(&life.path, &line.to_string());
        }
        let at = self.now() + life.late_ms;
        life.unwritten.push_back((at, line.to_string()));
    }

    fn begins_a_turn(&self, life: &mut Life) {
        life.busy = true;
        life.state = "working";
        life.written_ms = self.now();
        life.ends_ms = Some(self.now() + life.turn_ms);
    }

    fn reads(&self, n: usize, life: &mut Life, text: &str) {
        self.book.lock().unwrap().reached(n, text);
        let message = json!({"role": "user", "content": text});
        self.line(
            life,
            json!({"type": "user", "uuid": "u", "message": message}),
        );
        self.begins_a_turn(life);
    }

    pub(super) fn last_in_queue(&self, n: usize) -> Option<String> {
        self.lives.lock().unwrap()[n].queue.last().cloned()
    }

    pub(super) fn words_inside(&self, n: usize) -> Vec<String> {
        let lives = self.lives.lock().unwrap();
        let texts = lives[n].queue.iter().chain([&lives[n].boxed]);
        texts.flat_map(|text| words_in(text)).collect()
    }

    pub(super) fn takes(&self, n: usize, text: &str) {
        self.with(n, |life| self.submits(n, life, text));
    }

    fn submits(&self, n: usize, life: &mut Life, text: &str) {
        if !life.runs {
            return;
        }
        if !life.busy {
            return self.reads(n, life, text);
        }
        let entry = json!({"type": "queue-operation", "operation": "enqueue", "content": text});
        self.line(life, entry);
        life.queue.push(text.to_string());
    }

    pub(super) fn ends_the_turn(&self, n: usize) {
        self.with(n, |life| {
            if !life.runs || !life.busy {
                return;
            }
            life.busy = false;
            life.state = "done";
            life.written_ms = self.now();
            life.ends_ms = None;
            let queue = std::mem::take(&mut life.queue);
            for _ in &queue {
                let taken = json!({"type": "queue-operation", "operation": "dequeue"});
                self.line(life, taken);
            }
            for text in queue {
                self.reads(n, life, &text);
            }
        });
    }

    fn notes_who_asks(&self, n: usize) {
        let presses = self.presses.lock().unwrap().clone();
        let sending = || {
            let rows = self.store.sending().unwrap_or_default();
            rows.into_iter()
                .find(|row| row.session == JOBS[n])
                .map(|row| row.id)
        };
        *self.asks.lock().unwrap() = presses.or_else(sending);
    }

    fn may_start(&self, life: &Life) -> bool {
        let asks = self.asks.lock().unwrap();
        let pressed = asks.as_ref().is_some_and(|id| life.pressed.contains(id));
        !life.stopped || life.resumed || pressed
    }

    pub(super) fn starts(&self, n: usize, by: By) {
        self.with(n, |life| {
            if life.runs {
                return;
            }
            if by == By::Notchling && !self.may_start(life) {
                let what = format!("{} was stopped by the user and a message woke it", ROWS[n]);
                self.book.lock().unwrap().fault(Rule::Stopped, what);
            }
            life.pid += 1;
            life.started_ms = self.now();
            life.epoch += 1;
            life.runs = true;
            life.stopped = false;
            life.pressed.clear();
            life.service_ms = None;
            life.record_ms = None;
            life.state = "working";
            life.written_ms = self.now();
            if std::mem::take(&mut life.cut_off) {
                self.begins_a_turn(life);
            }
        });
    }

    pub(super) fn falls_asleep(&self, n: usize) {
        self.with(n, |life| {
            if life.runs && !life.busy && life.boxed.is_empty() {
                life.ends();
                life.cut_off = false;
                life.state = "done";
            }
        });
    }

    pub(super) fn dies(&self, n: usize, state: Option<&'static str>, serviced: bool) {
        let now = self.now();
        self.with(n, |life| {
            if !life.runs {
                return;
            }
            life.ends();
            if let Some(state) = state {
                life.state = state;
                life.written_ms = now;
            }
            life.service_ms = serviced.then_some(now + SERVICE_MS);
        });
    }

    pub(super) fn is_stopped(&self, n: usize, record: Record) {
        let now = self.now();
        self.files.stops.lock().unwrap().insert(JOBS[n].into(), now);
        self.with(n, |life| {
            life.ends();
            life.cut_off = false;
            life.stopped = true;
            life.pressed.clear();
            match record {
                Record::Now => {
                    life.state = "stopped";
                    life.written_ms = now;
                }
                Record::Late => life.record_ms = Some(now + RECORD_MS),
                Record::Never => {}
            }
        });
    }

    pub(super) fn drafts(&self, n: usize) {
        self.with(n, |life| {
            if life.runs && life.boxed.is_empty() {
                life.boxed = draft();
                life.epoch += 1;
            }
        });
    }

    pub(super) fn is_late(&self, n: usize, late_ms: i64) {
        self.with(n, |life| life.late_ms = late_ms);
    }

    pub(super) fn turns_take(&self, n: usize, turn_ms: i64) {
        let now = self.now();
        self.with(n, |life| {
            life.turn_ms = turn_ms;
            life.ends_ms = life.busy.then_some(now + turn_ms);
        });
    }

    pub(super) fn heals(&self) {
        for n in 0..2 {
            self.turns_take(n, 3_000);
            self.with(n, |life| {
                life.late_ms = 0;
                for (at, _) in &mut life.unwritten {
                    *at = 0;
                }
                life.wake = Wake::Works;
                life.door = Door::Open;
                if life.boxed == draft() {
                    life.boxed.clear();
                    life.epoch += 1;
                }
            });
        }
    }

    fn fires(&self, n: usize) {
        let now = self.now();
        let due = |at: Option<i64>| at.is_some_and(|at| at <= now);
        let (ends, serviced) = self.with(n, |life| {
            while life.unwritten.front().is_some_and(|(at, _)| *at <= now) {
                if let Some((_, line)) = life.unwritten.pop_front() {
                    append(&life.path, &line);
                }
            }
            if due(life.record_ms) {
                life.record_ms = None;
                life.state = "stopped";
                life.written_ms = now;
            }
            let serviced = due(life.service_ms);
            if serviced {
                life.service_ms = None;
            }
            (due(life.ends_ms) && life.runs && life.busy, serviced)
        });
        if ends {
            self.ends_the_turn(n);
        }
        if serviced {
            self.starts(n, By::Service);
        }
    }

    fn next_change(&self, target: i64) -> Option<(i64, usize)> {
        let lives = self.lives.lock().unwrap();
        (0..2)
            .filter_map(|n| lives[n].due().map(|at| (at, n)))
            .filter(|(at, _)| *at <= target)
            .min()
    }

    pub(super) fn idles_until(&self, target: i64, only_one: bool) {
        while let Some((at, n)) = self.next_change(target) {
            self.clock.fetch_max(at, Ordering::SeqCst);
            self.fires(n);
            if only_one {
                return;
            }
        }
        self.clock.fetch_max(target, Ordering::SeqCst);
    }

    pub(super) fn nothing_is_due(&self) -> bool {
        self.next_change(i64::MAX).is_none()
    }

    pub(super) fn the_mac_sleeps(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
        let mut lives = self.lives.lock().unwrap();
        for life in lives.iter_mut() {
            for (at, _) in &mut life.unwritten {
                *at += ms;
            }
            for at in [&mut life.ends_ms, &mut life.service_ms, &mut life.record_ms] {
                *at = at.map(|at| at + ms);
            }
        }
    }

    pub(super) fn begins_to_stop(&self, n: usize) {
        self.store.note_stop(JOBS[n], self.now()).unwrap();
        let respawns = &self.daemon().r.acting.respawns;
        if !respawns.in_flight(JOBS[n]) {
            std::mem::forget(respawns.stop_runs(JOBS[n]));
        }
        self.stops_next.lock().unwrap().push(n);
    }

    pub(super) fn finishes_its_stops(&self) {
        for n in std::mem::take(&mut *self.stops_next.lock().unwrap()) {
            self.user_stops(n);
            self.daemon().r.acting.respawns.stop_ran(JOBS[n]);
        }
    }

    pub(super) fn stops_without_the_daemon(&self) {
        for n in std::mem::take(&mut *self.stops_next.lock().unwrap()) {
            let record = self.with(n, |life| life.record);
            self.is_stopped(n, record);
        }
    }

    pub(super) fn moment(self: &Arc<Self>, at: Moment) {
        if !matches!(at, Moment::Looks | Moment::Wakes) {
            self.finishes_its_stops();
        }
        let deed = {
            let mut armed = self.armed.lock().unwrap();
            let found = armed.iter().position(|armed| armed.at == at);
            match found {
                Some(n) if armed[n].skip == 0 => Some(armed.remove(n).deed),
                Some(n) => {
                    armed[n].skip -= 1;
                    None
                }
                None => None,
            }
        };
        if let Some(deed) = deed {
            self.clock.fetch_add(1, Ordering::SeqCst);
            self.does(deed, at);
        }
    }

    pub(super) fn listens_for_looks(self: &Arc<Self>) {
        let armed = self.armed.lock().unwrap();
        if armed.iter().any(|armed| armed.at == Moment::Looks) {
            let world = self.clone();
            *self.files.during.lock().unwrap() = Some(Box::new(move || {
                world.listens_for_looks();
                world.moment(Moment::Looks);
            }));
        }
    }

    pub(super) fn door_is_set(&self, n: usize) {
        let shut = self.lives.lock().unwrap()[n].door == Door::Shut;
        self.daemon().r.refuse.store(shut, Ordering::SeqCst);
    }

    fn is_attached(self: &Arc<Self>) {
        let n = self.on.load(Ordering::SeqCst);
        self.notes_who_asks(n);
        self.moment(Moment::Attaches);
        let wakes = {
            let life = &self.lives.lock().unwrap()[n];
            let ended = matches!(life.state, "done" | "stopped");
            !life.runs && ended && matches!(life.wake, Wake::Works | Wake::OnlyByAttach)
        };
        if wakes {
            self.starts(n, By::Notchling);
        }
        let daemon = self.daemon();
        let life = &self.lives.lock().unwrap()[n];
        *daemon.r.screen.lock().unwrap() = life.screen();
        let dialog = DIALOG.iter().map(|l| l.to_string()).collect();
        let up = life.runs && life.door == Door::Dialog;
        *daemon.r.dialog.lock().unwrap() = up.then_some((dialog, true));
        let deaf = life.door == Door::IgnoresEnter;
        daemon.r.deaf.store(deaf, Ordering::SeqCst);
        let starting = match life.door {
            Door::NeverUp => NEVER_UP_MS,
            _ => 0,
        };
        daemon.r.starting.store(starting, Ordering::SeqCst);
    }

    fn hears(self: &Arc<Self>, job: &str) -> KeyHook {
        let n = JOBS.iter().position(|own| *own == job).unwrap();
        let born = self.lives.lock().unwrap()[n].epoch;
        let world = self.clone();
        let lives_on = move |world: &Shared| world.lives.lock().unwrap()[n].epoch == born;
        Arc::new(move |typed| {
            if !lives_on(&world) {
                return false;
            }
            if typed.starts_with(PASTE_START) {
                world.moment(Moment::Pastes);
            }
            if typed == ENTER {
                world.moment(Moment::Enters);
            }
            if !lives_on(&world) {
                return false;
            }
            world.with(n, |life| world.is_typed(n, life, typed));
            true
        })
    }

    fn is_typed(&self, n: usize, life: &mut Life, typed: &str) {
        if typed == clear_input() {
            life.boxed.clear();
        } else if typed == ENTER {
            if life.door != Door::IgnoresEnter && !life.boxed.is_empty() {
                let text = std::mem::take(&mut life.boxed);
                self.submits(n, life, &text);
            }
        } else if let Some(text) = typed.strip_prefix(PASTE_START) {
            let text = text.trim_end_matches(PASTE_END).replace('\r', "\n");
            life.boxed.push_str(&text);
        }
    }

    pub(super) fn forget(&self) {
        self.drops_the_daemon();
        set_clock_of_this_thread(None);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Claude(Arc<Shared>);

fn says(code: i32, words: &str) -> Result<LaunchOutput, LaunchError> {
    let (output, stderr) = match code {
        0 => (words.to_string(), String::new()),
        _ => (String::new(), words.to_string()),
    };
    Ok(LaunchOutput {
        code,
        output,
        stderr,
    })
}

impl Claude {
    fn respawns(&self, n: usize) -> Result<LaunchOutput, LaunchError> {
        let world = &self.0;
        if world.lives.lock().unwrap()[n].runs {
            let what = format!("{} runs and was started a second time", ROWS[n]);
            world.book.lock().unwrap().fault(Rule::OneProcess, what);
        }
        world.notes_who_asks(n);
        world.moment(Moment::Wakes);
        let wake = world.lives.lock().unwrap()[n].wake;
        let takes = match wake {
            Wake::Hangs | Wake::HangsButStarts => HUNG_MS,
            _ => COMMAND_MS,
        };
        world.idles_until(world.now() + takes, false);
        if world.lives.lock().unwrap()[n].runs {
            return says(1, "It is running already");
        }
        match wake {
            Wake::Works => {
                world.starts(n, By::Notchling);
                says(0, "")
            }
            Wake::HangsButStarts => {
                world.starts(n, By::Notchling);
                Err(LaunchError::Timeout(60))
            }
            Wake::Hangs => Err(LaunchError::Timeout(60)),
            Wake::OnlyByAttach | Wake::Refused => says(1, "No job to respawn"),
        }
    }

    fn resumes(&self, command: &Command) -> Result<LaunchOutput, LaunchError> {
        let world = &self.0;
        let named = |n: &usize| {
            let stem = world.lives.lock().unwrap()[*n]
                .path
                .file_stem()
                .unwrap()
                .to_owned();
            command
                .argv
                .iter()
                .any(|word| *word == stem.to_string_lossy())
        };
        let Some(n) = (0..2).find(named) else {
            return says(1, "No conversation");
        };
        world.idles_until(world.now() + COMMAND_MS, false);
        world.starts(n, By::Notchling);
        says(0, &format!("backgrounded · {}", JOBS[n]))
    }
}

impl Launcher for Claude {
    fn run(&self, command: &Command, _timeout: Duration) -> Result<LaunchOutput, LaunchError> {
        let known = |job: &str| JOBS.iter().position(|own| *own == job).unwrap();
        match job_command::read(command) {
            JobCommand::Stop(job) => {
                let n = known(job);
                let record = self.0.lives.lock().unwrap()[n].record;
                self.0.idles_until(self.0.now() + COMMAND_MS, false);
                self.0.is_stopped(n, record);
                says(0, "")
            }
            JobCommand::Respawn(job) => self.respawns(known(job)),
            JobCommand::Start { .. } => self.resumes(command),
            JobCommand::Other => says(0, ""),
        }
    }

    fn run_pty(&self, _script: &PtyScript) -> Result<bool, LaunchError> {
        Ok(true)
    }
}

struct Passing(Arc<Shared>);

struct Looks<'a>(&'a Arc<Shared>);

impl Waits for Looks<'_> {
    fn next(&mut self, deadline_ms: i64) {
        self.0.moment(Moment::Proves);
        self.0.idles_until(deadline_ms, true);
    }
}

impl Pause for Passing {
    fn watch(&self, _file: &Path, _any_jsonl: bool) -> Box<dyn Waits + '_> {
        self.0.moment(Moment::Typed);
        Box::new(Looks(&self.0))
    }

    fn sleep(&self, deadline_ms: i64) {
        self.0.moment(Moment::Proves);
        self.0.idles_until(deadline_ms, false);
    }
}
