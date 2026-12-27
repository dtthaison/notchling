use super::resuming::{record, refused, started, HELD, LOOK, RUNNING, SLOW};
use super::*;
use crate::acting_ops::{now_ms, ActingOps};
use crate::op_group::OpGroup;
use crate::outbox_courier::{live_files, ClaudeCourier};
use crate::outbox_ops::{Clock, OutboxOps, SendArgs};
use crate::outbox_postman::{Couriers, Postman, Postmen};
use crate::outbox_testkit::Script;
use notchling_engine::bridge::net::files::iso8601;
use notchling_engine::control::{LaunchError, PtyScript, CONFIG_DIR_VAR};
use notchling_engine::outbox::{OutboxStore, Row, State, Via, WAKE_AFTER_MS};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::Duration;

const JOB: &str = "abcd1234";
const TEXT: &str = "is it green?";
const OTHER_JOB: &str = "9f8e7d6c";

struct Wakes {
    claude: PathBuf,
    asked: Mutex<Sender<()>>,
    go: Mutex<Receiver<()>>,
    comes_up: AtomicBool,
    respawns: AtomicUsize,
    stops: AtomicUsize,
    stops_fail: AtomicBool,
    moves_to: Mutex<String>,
    ends_as: Mutex<&'static str>,
    stopped: Mutex<Vec<(String, Option<String>)>>,
}

impl Launcher for Wakes {
    fn run(&self, command: &Command, _: Duration) -> Result<LaunchOutput, LaunchError> {
        let held = || {
            self.asked.lock().unwrap().send(()).unwrap();
            let _ = self.go.lock().unwrap().recv_timeout(HELD);
        };
        let mut said = String::new();
        match command.argv.get(1).map(String::as_str) {
            Some("respawn") => {
                self.respawns.fetch_add(1, Ordering::SeqCst);
                held();
                if self.comes_up.load(Ordering::SeqCst) {
                    job_file(&self.claude, "working");
                    process_of_the_job(&self.claude);
                }
            }
            Some("stop") => {
                self.stops.fetch_add(1, Ordering::SeqCst);
                let lane = command.env.get(CONFIG_DIR_VAR).cloned().flatten();
                let job = command.argv[2].clone();
                self.stopped.lock().unwrap().push((job, lane));
                if self.stops_fail.load(Ordering::SeqCst) {
                    return Ok(LaunchOutput::failed(1, "it can't be stopped now"));
                }
                ends(&self.claude);
                job_file(&self.claude, *self.ends_as.lock().unwrap());
            }
            _ => {
                held();
                said = format!("backgrounded · {} (idle)\n", self.moves_to.lock().unwrap());
            }
        }
        Ok(LaunchOutput::ok(&said))
    }

    fn run_pty(&self, _: &PtyScript) -> Result<bool, LaunchError> {
        Err(LaunchError::Unsupported)
    }
}

fn ends(claude: &std::path::Path) {
    job_file(claude, "done");
    let _ = std::fs::remove_dir_all(claude.join("sessions"));
}

struct Both {
    _dir: Dir,
    claude: PathBuf,
    ops: Arc<ActingOps>,
    outbox: Arc<OutboxOps>,
    postmen: Postmen,
    launcher: Arc<Wakes>,
    script: Arc<Script>,
    writes: Arc<Mutex<Vec<String>>>,
    clock: Arc<AtomicI64>,
    go: Sender<()>,
}

fn both(tag: &str, state: &str) -> (Both, Receiver<()>) {
    let (dir, roots) = roots(&format!("both-{tag}"));
    let claude = dir.0.join("claude");
    job_file(&claude, state);
    let ((asked, asks), (go, waits)) = (channel(), channel());
    let launcher = Arc::new(Wakes {
        claude: claude.clone(),
        asked: Mutex::new(asked),
        go: Mutex::new(waits),
        comes_up: AtomicBool::new(true),
        respawns: AtomicUsize::new(0),
        stops: AtomicUsize::new(0),
        stops_fail: AtomicBool::new(false),
        moves_to: Mutex::new(OTHER_JOB.into()),
        ends_as: Mutex::new("done"),
        stopped: Mutex::default(),
    });
    let s = setup_in(
        true,
        PROMPT,
        sessions(),
        roots.clone(),
        Some(launcher.clone()),
    );
    let ops = Arc::new(s.ops);
    let clock = Arc::new(AtomicI64::new(now_ms() - WAKE_AFTER_MS));
    let ticks = clock.clone();
    let now: Clock = Arc::new(move || ticks.load(Ordering::SeqCst));
    let switch = ops.acting_switch();
    let outbox = OutboxOps::new(
        Arc::new(OutboxStore::in_memory_for_tests()),
        Arc::new(Mutex::new(sessions())),
        roots.clone(),
        switch.clone(),
        s.room.clone(),
        None,
    );
    let outbox = Arc::new(outbox.with_clock(now.clone()));
    ops.attach_outbox(outbox.clone());
    let courier =
        ClaudeCourier::with_files(ops.clone(), live_files(roots), now.clone(), Arc::default());
    let script = Arc::new(Script::default());
    let postmen = Postmen::build(
        outbox.clone(),
        Couriers::claude_only(Arc::new(courier)),
        script.clone(),
        switch,
        now,
    );
    let both = Both {
        _dir: dir,
        claude,
        ops,
        outbox,
        postmen,
        launcher,
        script,
        writes: s.writes,
        clock,
        go,
    };
    (both, asks)
}

impl Both {
    fn send(&self) -> (Row, Postman) {
        let row = self.outbox.send(&SendArgs {
            id: "job-a".into(),
            text: TEXT.into(),
            clear_box: false,
            options: None,
            via: Via::Chat,
        });
        (row.unwrap(), self.postmen.postman(JOB))
    }

    fn killed(&self) -> (Row, Postman) {
        let (row, mut p) = self.send();
        for _ in 0..WAKE_AFTER_MS / 1_000 {
            p.pass(self.now());
            assert_eq!(self.done(), (0, 0));
            self.clock.fetch_add(1_000, Ordering::SeqCst);
        }
        (row, p)
    }

    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    fn resume(&self) -> Result<Value, (ErrorCode, String)> {
        press(&self.ops).map_err(|e| (e.code, e.message))
    }

    fn done(&self) -> (usize, usize) {
        let typed = self.writes.lock().unwrap().concat();
        (
            self.launcher.respawns.load(Ordering::SeqCst),
            typed.matches(TEXT).count(),
        )
    }

    fn row(&self, row: &Row) -> Option<Row> {
        self.outbox.store().get(&row.id).unwrap()
    }

    fn why(&self) -> Value {
        let asked = json!({"session": "job-a"});
        let list = self.outbox.call(&app(), ops::OUTBOX_LIST, &asked).unwrap();
        list[0]["why"].clone()
    }
}

fn press(ops: &ActingOps) -> Result<Value, notchling_local_api::ApiError> {
    ops.resume_session(&json!({"id": "job-a"}))
}

#[test]
fn a_resume_while_a_message_wakes_the_session_waits_and_starts_nothing_more() {
    let (b, asks) = both("message-first", "done");
    let (row, mut p) = b.send();
    let (now, ops) = (b.now(), &b.ops);
    std::thread::scope(|scope| {
        let sent = scope.spawn(move || p.pass(now));
        asks.recv_timeout(HELD).unwrap();
        let pressed = scope.spawn(move || press(ops));
        std::thread::sleep(LOOK);
        assert!(!pressed.is_finished(), "it waits for the wake");
        b.go.send(()).unwrap();
        assert_eq!(pressed.join().unwrap().unwrap(), started().unwrap());
        sent.join().unwrap();
    });
    assert_eq!((b.done(), b.row(&row)), ((1, 1), None));
    assert_eq!(b.resume(), refused(RUNNING));
}

#[test]
fn a_resume_while_a_message_wakes_a_killed_session_says_that_it_is_being_started() {
    for comes_up in [true, false] {
        let (b, asks) = both(&format!("killed-{comes_up}"), "working");
        b.launcher.comes_up.store(comes_up, Ordering::SeqCst);
        let (row, mut p) = b.killed();
        let now = b.now();
        std::thread::scope(|scope| {
            let sent = scope.spawn(move || p.pass(now));
            asks.recv_timeout(HELD).unwrap();
            let e = press(&b.ops).unwrap_err();
            b.go.send(()).unwrap();
            assert_eq!((e.code, e.message.as_str()), (ErrorCode::Failed, SLOW));
            assert_eq!(e.data.unwrap()["reason"], "moving");
            sent.join().unwrap();
        });
        assert_eq!((b.done(), b.row(&row)), ((1, 1), None), "{comes_up}");
        let after = match comes_up {
            true => refused(RUNNING),
            false => Err((ErrorCode::Failed, SLOW.to_string())),
        };
        assert_eq!(b.resume(), after, "{comes_up}");
        assert_eq!(b.done(), (1, 1), "{comes_up}");
    }
}

#[test]
fn a_message_while_a_resume_starts_a_done_session_waits_and_goes_in_once() {
    let (b, asks) = both("resume-first", "done");
    let (row, mut p) = b.send();
    let (now, ops) = (b.now(), &b.ops);
    std::thread::scope(|scope| {
        let pressed = scope.spawn(move || press(ops));
        asks.recv_timeout(HELD).unwrap();
        let sent = scope.spawn(move || p.pass(now));
        std::thread::sleep(LOOK);
        assert!(!sent.is_finished(), "it waits for the resume");
        assert_eq!(b.done(), (1, 0));
        b.go.send(()).unwrap();
        assert_eq!(pressed.join().unwrap().unwrap(), started().unwrap());
        sent.join().unwrap();
    });
    assert_eq!((b.done(), b.row(&row)), ((1, 1), None));
}

#[test]
fn a_message_while_a_resume_starts_a_stopped_session_waits_and_goes_in_once() {
    let (b, asks) = both("resume-stopped", "stopped");
    let (row, mut p) = b.send();
    let ops = &b.ops;
    std::thread::scope(|scope| {
        let pressed = scope.spawn(move || press(ops));
        asks.recv_timeout(HELD).unwrap();
        p.pass(b.now());
        assert_eq!(b.why(), "waking");
        assert_eq!(b.done(), (1, 0));
        b.go.send(()).unwrap();
        assert_eq!(pressed.join().unwrap().unwrap(), started().unwrap());
    });
    p.pass(b.now() + 1_000);
    assert_eq!((b.done(), b.row(&row)), ((1, 1), None));
}

#[path = "stop_wake_tests.rs"]
mod stops;

#[test]
fn a_stop_counts_until_the_session_has_written_something_newer() {
    let (b, _asks) = both("noted", "working");
    assert_eq!(b.ops.stop_noted(JOB), None);
    let stop = json!({"id": "job-a"});
    b.ops.call(&app(), ops::SESSION_STOP, &stop).unwrap();
    let at = b.ops.stop_noted(JOB).expect("the stop is noted");
    for (later, state, noted) in [
        (9_000, State::Stopped, true),
        (12_000, State::Waiting, false),
    ] {
        let working =
            json!({"state": "working", "sessionId": SESSION, "updatedAt": iso8601(at + later)});
        record(&b.claude, JOB, &working);
        assert_eq!(b.ops.stop_noted(JOB).is_some(), noted, "{later}");
        let (row, mut p) = b.send();
        p.pass(b.now());
        assert_eq!(b.row(&row).unwrap().state, state, "{later}");
        assert_eq!(b.done(), (0, 0), "{later}");
        b.outbox
            .call(&app(), ops::OUTBOX_REMOVE, &json!({"id": row.id}))
            .unwrap();
    }
}
