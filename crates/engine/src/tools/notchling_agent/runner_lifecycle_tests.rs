use super::race_tests::{ignoring, long_close};
use super::tests::{options, pick, responder, rig, rig_timed, say, started, until, Events, Rig};
use super::*;
use crate::tools::acp::fake::{FakeHandle, FakeSpawner, Responder};
use crate::tools::acp::{Killer, Spawned, Spawner, ToolProcess};
use crate::tools::notchling_agent::state::Key;
use crate::tools::notchling_agent::Change;
use serde_json::json;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};

pub(super) const LONG: Duration = Duration::from_secs(10);

pub(super) fn settled(rig: &Rig) -> Vec<Change> {
    static MARKS: AtomicU64 = AtomicU64::new(0);
    let mark = format!("mark-{}", MARKS.fetch_add(1, Ordering::SeqCst));
    let sent = rig.runner.inner.out.send((mark.clone(), Change::Chunk));
    assert!(sent.is_ok());
    let pairs = || rig.events.0.lock().unwrap().clone();
    until("the mark", || pairs().iter().any(|(s, _)| *s == mark));
    let all = pairs().into_iter();
    all.filter(|(s, _)| !s.starts_with("mark-"))
        .map(|(_, c)| c)
        .collect()
}

pub(super) fn rig_built(spawner: FakeSpawner, timing: Timing, wire_wait: Duration) -> Rig {
    let spawner = Arc::new(spawner);
    let events = Arc::new(Events::default());
    let clock = Arc::new(AtomicU64::new(1_000));
    let c = clock.clone();
    let runner = Runner::build(
        spawner.clone(),
        Some("/fake/notchling".into()),
        events.clone(),
        Arc::new(move || c.load(Ordering::SeqCst) as f64),
        timing,
        wire_wait,
    );
    Rig {
        runner,
        events,
        spawner,
        clock,
    }
}

pub(super) fn gated(method: &'static str) -> (FakeSpawner, Sender<()>) {
    let (open, gate) = channel::<()>();
    let gate: Mutex<Receiver<()>> = Mutex::new(gate);
    let good = responder();
    let wrapped: Responder = Arc::new(move |m, host| {
        if m["method"] == method {
            let _ = gate.lock().unwrap().recv_timeout(LONG);
        }
        good(m, host);
    });
    (FakeSpawner::with_responder(wrapped), open)
}

pub(super) fn failed(why: &str) -> Change {
    Change::TurnEnded {
        stop: None,
        error: Some(why.into()),
    }
}

fn idle_launch(rig: &Rig, n: usize) -> (Arc<Live>, FakeHandle) {
    let inner = &rig.runner.inner;
    let ready: super::super::live::Ready = Box::new(|_, _, _| {});
    let key = Key::Starting(1_000 + n);
    let (live, created) = inner.launch("/w", key, ready, &mut None, None).unwrap();
    assert!(created);
    (live, rig.spawner.spawned().pop().unwrap())
}

fn timed_out() -> Result<String, RunError> {
    Err(RunError::Start("too late".into()))
}

pub(super) fn check_stream(all: &[Change]) {
    let closed = all.iter().filter(|c| **c == Change::Closed).count();
    assert_eq!(closed, 1, "{all:?}");
    assert_eq!(all.last(), Some(&Change::Closed), "{all:?}");
    let mut shown: Vec<String> = Vec::new();
    let mut turns = 0;
    for change in all {
        match change {
            Change::Permission(p) => {
                assert!(shown.is_empty(), "two permissions wait at once: {all:?}");
                shown.push(p.rpc_text());
            }
            Change::PermissionGone { rpc_id, .. } => {
                assert_eq!(shown.pop().as_ref(), Some(rpc_id), "{all:?}");
            }
            Change::Working => {
                assert_eq!(turns, 0, "{all:?}");
                turns += 1;
            }
            Change::TurnEnded { .. } => {
                assert_eq!(turns, 1, "{all:?}");
                turns -= 1;
            }
            _ => {}
        }
    }
    assert!(shown.is_empty() && turns == 0, "{all:?}");
}

#[test]
fn a_host_that_stopped_after_it_was_opened_takes_no_prompt_while_loading() {
    let rig = rig_timed(ignoring("session/load"), long_close());
    let inner = &rig.runner.inner;
    let live = inner.open("old", "/w", &mut None, None).unwrap();
    assert!(inner.finish(&live, None));
    assert_eq!(
        inner.prompt(&live, "x", "o", Delivery::Queue),
        Err(RunError::Closing)
    );
    assert_eq!(settled(&rig), [Change::Closed]);
    assert!(rig.runner.hosts().is_empty());
}

#[test]
fn a_host_that_stopped_after_it_was_opened_starts_no_turn() {
    let rig = rig();
    let (id, host) = started(&rig);
    let inner = &rig.runner.inner;
    let live = inner.open(&id, "/work", &mut None, None).unwrap();
    host.die(None);
    rig.events.wait("Closed", |c| *c == Change::Closed);
    assert_eq!(
        inner.prompt(&live, "x", "o", Delivery::Queue),
        Err(RunError::Closing)
    );
    assert!(host.requests("session/prompt").is_empty());
    assert_eq!(settled(&rig), [Change::Started, Change::Closed]);
}

struct Broken(Arc<FakeSpawner>);

impl Spawner for Broken {
    fn spawn(&self, program: &str, args: &[String], folder: &str) -> Result<Spawned, String> {
        let spawned = self.0.spawn(program, args, folder)?;
        if let Some(host) = self.0.spawned().pop() {
            host.break_pipe();
        }
        Ok(spawned)
    }
}

#[test]
fn a_prompt_that_opens_a_host_ends_with_that_host() {
    let rig = rig();
    let runner = Runner::new(
        Arc::new(Broken(rig.spawner.clone())),
        Some("/fake/notchling".into()),
        rig.events.clone(),
        Arc::new(|| 0.0),
        Timing::default(),
    );
    assert_eq!(
        runner.prompt("old", "/w", "x", "o1", Delivery::Queue),
        Ok(Route::Loading)
    );
    rig.events.wait("Closed", |c| *c == Change::Closed);
    assert_eq!(
        rig.events.all(),
        [failed("Notchling Agent stopped."), Change::Closed]
    );
    assert!(runner.hosts().is_empty() && rig.spawner.spawned()[0].killed());
}

#[test]
fn a_prompt_after_its_host_died_starts_a_new_host() {
    let rig = rig();
    let (id, host) = started(&rig);
    host.die(Some("boom"));
    rig.events.wait("Closed", |c| *c == Change::Closed);
    assert!(!rig.runner.is_open(&id));
    say(&rig, &id, "again", "o1", Delivery::Queue);
    rig.events.wait("Working", |c| *c == Change::Working);
    assert_eq!(rig.spawner.spawned().len(), 2);
    assert!(host.requests("session/prompt").is_empty());
    let all = settled(&rig);
    let closed = all.iter().position(|c| *c == Change::Closed).unwrap();
    let again = all.iter().rposition(|c| *c == Change::Started).unwrap();
    assert!(closed < again, "{all:?}");
}

#[test]
fn a_host_that_is_gone_but_has_not_left_is_hidden_and_keeps_its_session() {
    let rig = rig_timed(FakeSpawner::with_responder(responder()), long_close());
    let (id, _host) = started(&rig);
    let live = rig.runner.inner.host(&id).unwrap();
    assert!(live.lock().gone(None));
    assert!(!rig.runner.is_open(&id) && !rig.runner.is_working(&id));
    assert!(rig.runner.hosts().is_empty());
    assert!(rig.runner.permission(&id).is_none() && rig.runner.config(&id).is_empty());
    assert_eq!(rig.runner.open(&id, "/work"), Err(RunError::Closing));
    assert_eq!(
        rig.runner.prompt(&id, "/work", "x", "o", Delivery::Queue),
        Err(RunError::Closing)
    );
    assert!(rig.runner.take_back(&id, "o").is_err());
    assert_eq!(rig.spawner.spawned().len(), 1);
    assert_eq!(settled(&rig), [Change::Started]);
}

#[test]
fn opening_a_closing_host_is_refused() {
    let rig = rig_timed(FakeSpawner::with_responder(responder()), long_close());
    let (id, host) = started(&rig);
    rig.runner.close(&id);
    assert_eq!(rig.runner.open(&id, "/work"), Err(RunError::Closing));
    assert!(rig.runner.take_back(&id, "o").is_err());
    assert_eq!(
        rig.runner.set_option(&id, "model", "b"),
        Err(RunError::Closing)
    );
    assert!(rig.runner.is_open(&id));
    assert_eq!(rig.spawner.spawned().len(), 1);
    host.die(None);
}

#[test]
fn a_start_whose_deadline_passed_is_stopped_and_a_late_session_is_refused() {
    let rig = rig_timed(ignoring("session/new"), long_close());
    let inner = &rig.runner.inner;
    let (live, host) = idle_launch(&rig, 0);
    assert_eq!(inner.conclude(&live, timed_out()), timed_out());
    assert!(host.killed());
    assert!(inner.adopt(&live, &json!({"sessionId": "late"})).is_err());
    assert!(inner.lock_live().is_empty());
    assert_eq!(inner.reserved.load(Ordering::SeqCst), 0);
    assert_eq!(settled(&rig), []);
}

#[test]
fn a_session_that_arrives_just_before_the_deadline_is_kept() {
    let rig = rig_timed(ignoring("session/new"), long_close());
    let inner = &rig.runner.inner;
    let (live, host) = idle_launch(&rig, 0);
    assert_eq!(
        inner.adopt(&live, &json!({"sessionId": "made"})),
        Ok("made".into())
    );
    assert_eq!(inner.conclude(&live, timed_out()), Ok("made".into()));
    assert!(!host.killed());
    assert_eq!(rig.runner.hosts(), ["made"]);
    assert_eq!(settled(&rig), [Change::Started]);
}

#[test]
fn a_start_refused_after_its_deadline_is_stopped_too() {
    let rig = rig_timed(ignoring("session/new"), long_close());
    let inner = &rig.runner.inner;
    let (first, kept) = idle_launch(&rig, 0);
    let (second, extra) = idle_launch(&rig, 1);
    assert!(inner.adopt(&first, &json!({"sessionId": "dup"})).is_ok());
    let refused = inner.adopt(&second, &json!({"sessionId": "dup"}));
    assert!(refused.is_err());
    assert_eq!(inner.lock_live().len(), 2);
    assert!(inner.conclude(&second, refused).is_err());
    assert!(extra.killed() && !kept.killed());
    assert_eq!(inner.lock_live().len(), 1);
    assert_eq!(rig.runner.hosts(), ["dup"]);
    assert_eq!(settled(&rig), [Change::Started]);
}

#[test]
fn starts_that_race_their_deadline_never_leak_a_host() {
    let slow: Responder = Arc::new(|m, host| {
        let result = match m["method"].as_str() {
            Some("initialize") => json!({}),
            Some("session/new") => {
                let (host, id) = (host.clone(), m["id"].clone());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(10));
                    let made = json!({"sessionId": format!("s{id}")});
                    host.push(&json!({"jsonrpc": "2.0", "id": id, "result": made}));
                });
                return;
            }
            _ => return,
        };
        host.push(&json!({"jsonrpc": "2.0", "id": m["id"], "result": result}));
    });
    let timing = Timing {
        load: 0.01,
        ..long_close()
    };
    let rig = rig_timed(FakeSpawner::with_responder(slow), timing);
    let mut made = 0;
    for _ in 0..24 {
        let result = rig.runner.start("/work", &pick());
        let host = rig.spawner.spawned().pop().unwrap();
        match result {
            Ok(id) => {
                made += 1;
                assert!(!host.killed());
                assert_eq!(rig.runner.hosts(), std::slice::from_ref(&id));
                let live = rig.runner.inner.host(&id).unwrap();
                assert!(rig.runner.inner.finish(&live, None));
            }
            Err(_) => assert!(host.killed()),
        }
        assert!(rig.runner.inner.lock_live().is_empty());
        assert_eq!(rig.runner.inner.reserved.load(Ordering::SeqCst), 0);
    }
    let all = settled(&rig);
    assert_eq!(all.iter().filter(|c| **c == Change::Started).count(), made);
    assert_eq!(all.iter().filter(|c| **c == Change::Closed).count(), made);
    assert_eq!(all.len(), made * 2);
}

#[test]
fn a_start_closed_before_its_session_arrives_fails_and_announces_nothing() {
    let rig = rig_timed(ignoring("session/new"), long_close());
    let (result, host) = std::thread::scope(|s| {
        let starting = s.spawn(|| rig.runner.start("/work", &pick()));
        until("the host", || !rig.spawner.spawned().is_empty());
        let host = rig.spawner.spawned().remove(0);
        until("session/new", || !host.requests("session/new").is_empty());
        assert!(rig.runner.hosts().is_empty());
        rig.runner.close_all();
        assert!(host.killed());
        let new = host.requests("session/new").remove(0);
        host.push(&json!({"jsonrpc": "2.0", "id": new["id"], "result": {"sessionId": "s0"}}));
        (starting.join().unwrap(), host)
    });
    assert!(matches!(result, Err(RunError::Start(why)) if why.contains("was closed")));
    assert!(host.killed());
    assert!(rig.runner.inner.lock_live().is_empty());
    assert!(!rig.runner.is_open("s0"));
    assert_eq!(settled(&rig), []);
}

struct Touchy {
    inner: Box<dyn ToolProcess>,
    panics: Arc<AtomicBool>,
}

impl ToolProcess for Touchy {
    fn write_line(&mut self, line: &str) -> std::io::Result<()> {
        self.inner.write_line(line)
    }

    fn killer(&self) -> Arc<dyn Killer> {
        self.inner.killer()
    }

    fn close_input(&mut self) {
        assert!(!self.panics.load(Ordering::SeqCst), "close_input");
        self.inner.close_input();
    }
}

struct TouchySpawner {
    inner: Arc<FakeSpawner>,
    panics: Arc<AtomicBool>,
    spawn_panics: Arc<AtomicBool>,
}

impl Spawner for TouchySpawner {
    fn spawn(&self, program: &str, args: &[String], folder: &str) -> Result<Spawned, String> {
        assert!(!self.spawn_panics.load(Ordering::SeqCst), "spawn");
        let spawned = self.inner.spawn(program, args, folder)?;
        Ok(Spawned {
            process: Box::new(Touchy {
                inner: spawned.process,
                panics: self.panics.clone(),
            }),
            output: spawned.output,
        })
    }
}

fn touchy(rig: &Rig) -> (Runner, Arc<AtomicBool>, Arc<AtomicBool>) {
    let (panics, spawn_panics) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let c = rig.clock.clone();
    let runner = Runner::new(
        Arc::new(TouchySpawner {
            inner: rig.spawner.clone(),
            panics: panics.clone(),
            spawn_panics: spawn_panics.clone(),
        }),
        Some("/fake/notchling".into()),
        rig.events.clone(),
        Arc::new(move || c.load(Ordering::SeqCst) as f64),
        Timing {
            kill_after: 0.05,
            ..Timing::default()
        },
    );
    (runner, panics, spawn_panics)
}

#[test]
fn a_panic_while_evicting_gives_the_reserved_place_back_and_the_host_still_goes() {
    let rig = rig();
    let (runner, panics, _) = touchy(&rig);
    for _ in 0..8 {
        rig.clock.fetch_add(10, Ordering::SeqCst);
        runner.start("/work", &pick()).unwrap();
    }
    panics.store(true, Ordering::SeqCst);
    let ninth = catch_unwind(AssertUnwindSafe(|| runner.start("/work", &pick())));
    assert!(ninth.is_err());
    assert_eq!(runner.inner.reserved.load(Ordering::SeqCst), 0);
    panics.store(false, Ordering::SeqCst);
    rig.events.wait("Closed", |c| *c == Change::Closed);
    assert!(rig.spawner.spawned()[0].killed());
    assert_eq!(runner.hosts().len(), 7);
    assert!(runner.start("/work", &pick()).is_ok());
    assert_eq!(rig.spawner.spawned().len(), 9);
}

#[test]
fn a_spawn_that_panics_or_fails_gives_the_reserved_place_back() {
    let rig = rig();
    let (runner, _, spawn_panics) = touchy(&rig);
    spawn_panics.store(true, Ordering::SeqCst);
    let first = catch_unwind(AssertUnwindSafe(|| runner.start("/work", &pick())));
    assert!(first.is_err());
    assert_eq!(runner.inner.reserved.load(Ordering::SeqCst), 0);
    spawn_panics.store(false, Ordering::SeqCst);
    rig.spawner.refuse_with("no such file");
    assert!(runner.start("/work", &pick()).is_err());
    assert_eq!(runner.inner.reserved.load(Ordering::SeqCst), 0);
    assert!(runner.inner.lock_live().is_empty());
}

#[test]
fn a_timing_that_is_not_a_time_does_not_panic() {
    let hasty = Timing {
        load: -1.0,
        ..long_close()
    };
    let rig = rig_timed(ignoring("session/new"), hasty);
    assert!(rig.runner.start("/work", &pick()).is_err());
    assert!(rig.spawner.spawned()[0].killed());
    assert!(rig.runner.inner.lock_live().is_empty());
    let abrupt = Timing {
        kill_after: f64::NAN,
        ..Timing::default()
    };
    let rig = rig_timed(FakeSpawner::with_responder(responder()), abrupt);
    let (id, host) = started(&rig);
    rig.runner.close(&id);
    rig.events.wait("Closed", |c| *c == Change::Closed);
    assert!(host.killed());
}

#[test]
fn set_option_on_a_host_still_loading_waits_for_the_load_then_applies() {
    let rig = rig_timed(ignoring("session/load"), long_close());
    rig.runner.open("old", "/w").unwrap();
    let host = rig.spawner.spawned().remove(0);
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while host.requests("session/load").is_empty() {
        assert!(std::time::Instant::now() < end, "no session/load");
        std::thread::sleep(Duration::from_millis(5));
    }
    let load = host.requests("session/load").remove(0);
    let late = host.clone();
    let id = load["id"].clone();
    let pusher = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        late.push(&json!({"jsonrpc": "2.0", "id": id, "result":
            {"configOptions": options("a")}}));
    });
    let set = rig.runner.set_option("old", "model", "b");
    pusher.join().unwrap();
    assert_eq!(set, Ok(()), "{set:?}");
    assert_eq!(host.requests("session/set_config_option").len(), 1);
    host.die(None);
}

#[test]
fn set_option_with_an_enormous_load_wait_does_not_panic() {
    let huge = Timing {
        load: 1.0e19,
        ..Timing::default()
    };
    let rig = rig_timed(FakeSpawner::with_responder(responder()), huge);
    let (id, _host) = started(&rig);
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        rig.runner.set_option(&id, "model", "b")
    }));
    assert!(outcome.is_ok(), "set_option panicked");
}

#[test]
fn closing_reports_a_host_that_is_closing_and_nothing_else() {
    let rig = rig_timed(ignoring("session/cancel"), long_close());
    let (id, host) = started(&rig);
    assert!(!rig.runner.closing(&id));
    rig.runner.close(&id);
    assert!(rig.runner.closing(&id));
    host.die(None);
    until("gone", || !rig.runner.is_open(&id));
    assert!(!rig.runner.closing(&id));
}

#[test]
fn a_host_with_an_enormous_kill_wait_closes_without_a_panic() {
    let huge = Timing {
        kill_after: 1.0e19,
        ..Timing::default()
    };
    let rig = rig_timed(FakeSpawner::with_responder(responder()), huge);
    let (id, host) = started(&rig);
    let outcome = catch_unwind(AssertUnwindSafe(|| rig.runner.close(&id)));
    assert!(outcome.is_ok(), "close panicked");
    host.die(None);
    until("gone", || !rig.runner.is_open(&id));
}

#[test]
fn set_option_with_an_enormous_load_wait_still_waits_for_a_loading_host() {
    let huge = Timing {
        load: 1.0e19,
        ..long_close()
    };
    let rig = rig_timed(ignoring("session/load"), huge);
    rig.runner.open("old", "/w").unwrap();
    let host = rig.spawner.spawned().remove(0);
    until("session/load", || !host.requests("session/load").is_empty());
    let load = host.requests("session/load").remove(0);
    let (late, id) = (host.clone(), load["id"].clone());
    let pusher = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        late.push(&json!({"jsonrpc": "2.0", "id": id, "result":
            {"configOptions": options("a")}}));
    });
    let set = rig.runner.set_option("old", "model", "b");
    pusher.join().unwrap();
    assert_eq!(set, Ok(()), "{set:?}");
    host.die(None);
}

#[test]
fn set_option_on_a_session_with_no_host_says_it_is_closing() {
    let rig = rig();
    assert_eq!(
        rig.runner.set_option("nope", "model", "b"),
        Err(RunError::Closing)
    );
}

#[test]
fn a_wait_that_is_not_a_number_is_the_default_and_a_huge_one_is_an_hour() {
    let odd = |wait: f64| Timing {
        load: wait,
        kill_after: wait,
        ..Timing::default()
    };
    assert_eq!(odd(f64::NAN).load_wait(), Duration::from_secs(60));
    assert_eq!(odd(f64::INFINITY).load_wait(), Duration::from_secs(60));
    assert_eq!(odd(f64::NAN).kill_wait(), Duration::from_secs(5));
    assert_eq!(odd(1.0e19).load_wait(), Duration::from_secs(3_600));
    assert_eq!(odd(1.9e19).kill_wait(), Duration::from_secs(3_600));
    assert_eq!(odd(-1.0).load_wait(), Duration::ZERO);
    assert_eq!(odd(0.25).kill_wait(), Duration::from_millis(250));
}

#[test]
fn set_option_with_a_load_wait_that_is_not_a_number_still_waits_for_a_loading_host() {
    let odd = Timing {
        load: f64::NAN,
        ..long_close()
    };
    let rig = rig_timed(ignoring("session/load"), odd);
    rig.runner.open("old", "/w").unwrap();
    let host = rig.spawner.spawned().remove(0);
    until("session/load", || !host.requests("session/load").is_empty());
    let load = host.requests("session/load").remove(0);
    let (late, id) = (host.clone(), load["id"].clone());
    let pusher = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        late.push(&json!({"jsonrpc": "2.0", "id": id, "result":
            {"configOptions": options("a")}}));
    });
    let set = rig.runner.set_option("old", "model", "b");
    pusher.join().unwrap();
    assert_eq!(set, Ok(()), "{set:?}");
    host.die(None);
}

#[test]
fn the_options_follow_the_answers_in_order_whoever_reads_its_answer_first() {
    let rig = rig_timed(ignoring("session/set_config_option"), Timing::default());
    let (id, host) = started(&rig);
    let first = rig.runner.ask_option(&id, "model", "b", LONG).unwrap();
    let second = rig.runner.ask_option(&id, "model", "a", LONG).unwrap();
    let asked = host.requests("session/set_config_option");
    assert_eq!(asked.len(), 2);
    for (request, current) in asked.iter().zip(["b", "a"]) {
        host.push(&json!({"jsonrpc": "2.0", "id": request["id"], "result":
            {"configOptions": options(current)}}));
    }
    assert_eq!(second.wait(LONG), Ok(()));
    assert_eq!(first.wait(LONG), Ok(()));
    assert_eq!(rig.runner.config(&id)[0].current, "a");
    host.die(None);
}

fn late() -> Result<(), RunError> {
    Err(RunError::Refused(
        "Notchling Agent didn't answer in time.".into(),
    ))
}

fn set_within(rig: &Rig, id: &str, within: Duration) -> Receiver<Result<(), RunError>> {
    let (told, heard) = channel();
    let (runner, id) = (rig.runner.clone(), id.to_string());
    std::thread::spawn(move || {
        let _ = told.send(runner.set_option_within(&id, "model", "b", within));
    });
    heard
}

#[test]
fn set_option_gives_up_on_a_loading_host_when_the_time_it_was_given_ends() {
    let rig = rig_timed(ignoring("session/load"), long_close());
    rig.runner.open("old", "/w").unwrap();
    let host = rig.spawner.spawned().remove(0);
    until("session/load", || !host.requests("session/load").is_empty());
    let heard = set_within(&rig, "old", Duration::from_millis(200));
    assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(late()));
    assert!(host.requests("session/set_config_option").is_empty());
    assert!(rig.runner.is_open("old"));
    host.die(None);
}

#[test]
fn set_option_stops_waiting_for_the_answer_when_the_time_it_was_given_ends() {
    let rig = rig_timed(ignoring("session/set_config_option"), long_close());
    let (id, host) = started(&rig);
    let heard = set_within(&rig, &id, Duration::from_millis(200));
    assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(late()));
    assert_eq!(host.requests("session/set_config_option").len(), 1);
    assert!(rig.runner.is_open(&id));
    host.die(None);
}
