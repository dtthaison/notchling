use super::lifecycle_tests::{gated, rig_built, LONG};
use super::race_tests::long_close;
use super::tests::{pick, responder, rig, say, started, until};
use super::*;
use crate::tools::acp::fake::FakeSpawner;
use crate::tools::acp::{Spawned, Spawner};
use crate::tools::notchling_agent::state::Key;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const SOON: Duration = Duration::from_secs(1);

struct Paused {
    inner: Arc<FakeSpawner>,
    reached: Mutex<Sender<()>>,
    go: Mutex<Receiver<()>>,
}

impl Spawner for Paused {
    fn spawn(&self, program: &str, args: &[String], folder: &str) -> Result<Spawned, String> {
        let _ = self.reached.lock().unwrap().send(());
        let _ = self.go.lock().unwrap().recv_timeout(LONG);
        self.inner.spawn(program, args, folder)
    }
}

struct Bench {
    runner: Runner,
    spawner: Arc<FakeSpawner>,
    reached: Receiver<()>,
    go: Sender<()>,
}

impl Bench {
    fn wait(&self) {
        self.reached
            .recv_timeout(LONG)
            .expect("the spawn never began");
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        self.runner.close_all();
        for host in self.spawner.spawned() {
            host.die(None);
        }
    }
}

fn paused(spawner: FakeSpawner, timing: Timing) -> Bench {
    let spawner = Arc::new(spawner);
    let (reached_tx, reached) = channel();
    let (go, go_rx) = channel();
    let runner = Runner::build(
        Arc::new(Paused {
            inner: spawner.clone(),
            reached: Mutex::new(reached_tx),
            go: Mutex::new(go_rx),
        }),
        Some("/fake/notchling".into()),
        Arc::new(super::tests::Events::default()),
        Arc::new(|| 1_000.0),
        timing,
        Duration::from_millis(100),
    );
    Bench {
        runner,
        spawner,
        reached,
        go,
    }
}

fn brief() -> Timing {
    Timing {
        load: 3.0,
        kill_after: 3.0,
        ..Timing::default()
    }
}

#[test]
fn closing_every_host_during_a_spawn_cancels_the_start_and_the_late_child_is_killed_unheard() {
    let b = paused(FakeSpawner::new(), brief());
    let made = std::thread::scope(|s| {
        let starting = s.spawn(|| b.runner.start("/work", &pick()));
        b.wait();
        b.runner.close_all();
        assert!(b.runner.inner.lock_live().is_empty());
        let began = Instant::now();
        b.go.send(()).unwrap();
        let made = starting.join().unwrap();
        assert!(began.elapsed() < SOON, "the start waited for the child");
        made
    });
    assert!(matches!(made, Err(RunError::Start(_))), "{made:?}");
    let host = b.spawner.spawned().pop().unwrap();
    assert!(host.killed());
    assert!(host.written().is_empty(), "{:?}", host.written());
    assert!(b.runner.inner.lock_live().is_empty());
}

#[test]
fn closing_every_host_during_a_spawn_cancels_the_open_and_the_late_child_is_killed_unheard() {
    let b = paused(FakeSpawner::new(), brief());
    let made = std::thread::scope(|s| {
        let opening = s.spawn(|| b.runner.open("old", "/work"));
        b.wait();
        b.runner.close_all();
        assert!(!b.runner.is_open("old"));
        b.go.send(()).unwrap();
        opening.join().unwrap()
    });
    assert!(made.is_err(), "{made:?}");
    let host = b.spawner.spawned().pop().unwrap();
    assert!(host.killed());
    assert!(host.written().is_empty(), "{:?}", host.written());
    assert!(b.runner.inner.lock_live().is_empty());
}

#[test]
fn closing_every_host_wakes_a_start_that_waits_for_its_child() {
    let b = paused(FakeSpawner::new(), brief());
    let made = std::thread::scope(|s| {
        let starting = s.spawn(|| b.runner.start("/work", &pick()));
        b.wait();
        b.go.send(()).unwrap();
        until("the child to be asked", || {
            let hosts = b.spawner.spawned();
            hosts.first().is_some_and(|h| !h.written().is_empty())
        });
        let began = Instant::now();
        b.runner.close_all();
        let made = starting.join().unwrap();
        assert!(began.elapsed() < SOON, "the start waited for the child");
        made
    });
    assert!(matches!(made, Err(RunError::Start(_))), "{made:?}");
    assert!(b.spawner.spawned().pop().unwrap().killed());
    assert!(b.runner.inner.lock_live().is_empty());
}

#[test]
fn a_host_that_is_still_spawning_is_seen_and_no_waiting_caller_stops_it() {
    let b = paused(FakeSpawner::with_responder(responder()), brief());
    std::thread::scope(|s| {
        let opening = s.spawn(|| b.runner.open("old", "/work"));
        b.wait();
        assert!(b.runner.is_open("old"));
        b.runner.reap();
        b.runner.cancel("old");
        assert!(b.runner.is_open("old"));
        b.go.send(()).unwrap();
        opening.join().unwrap().unwrap();
    });
    let host = b.spawner.spawned().pop().unwrap();
    until("the session to load", || {
        !host.requests("session/load").is_empty()
    });
    assert!(!host.killed());
    assert_eq!(b.spawner.calls().len(), 1);
}

#[test]
fn a_second_open_during_a_spawn_shares_the_first_and_spawns_nothing() {
    let b = paused(FakeSpawner::with_responder(responder()), brief());
    std::thread::scope(|s| {
        let opening = s.spawn(|| b.runner.open("old", "/work"));
        b.wait();
        b.runner.open("old", "/work").unwrap();
        b.go.send(()).unwrap();
        opening.join().unwrap().unwrap();
    });
    assert_eq!(b.spawner.calls().len(), 1);
}

#[test]
fn a_start_or_open_from_before_the_last_close_of_every_host_is_refused_and_touches_nothing() {
    let rig = rig();
    let before = rig.runner.epoch();
    rig.runner.close_all();
    assert!(rig.runner.start_at(before, "/work", &pick()).is_err());
    assert!(rig.runner.open_at(before, "old", "/work").is_err());
    assert!(rig.spawner.calls().is_empty());
    let (id, host) = started(&rig);
    assert!(rig.runner.open_at(before, &id, "/work").is_err());
    assert!(rig.runner.is_open(&id));
    assert!(!host.input_closed() && !host.killed());
    let now = rig.runner.epoch();
    rig.runner.open_at(now, &id, "/work").unwrap();
    assert_eq!(rig.runner.start_at(now, "/work", &pick()).unwrap(), "s1");
    rig.runner.close_all();
    for host in rig.spawner.spawned() {
        host.die(None);
    }
}

fn full(rig: &super::tests::Rig) -> Vec<String> {
    let start = |_| rig.runner.start("/work", &pick()).unwrap();
    (0..8).map(start).collect()
}

fn untouched(rig: &super::tests::Rig, ids: &[String]) {
    assert!(ids.iter().all(|id| rig.runner.is_open(id)));
    let hosts = rig.spawner.spawned();
    assert_eq!(hosts.len(), 8);
    assert!(hosts.iter().all(|h| !h.input_closed() && !h.killed()));
    rig.runner.close_all();
    for host in hosts {
        host.die(None);
    }
}

#[test]
fn a_start_or_open_from_before_the_last_close_makes_no_room_for_itself_at_the_host_limit() {
    let rig = rig();
    let before = rig.runner.epoch();
    rig.runner.close_all();
    let ids = full(&rig);
    assert!(rig.runner.start_at(before, "/work", &pick()).is_err());
    assert!(rig.runner.open_at(before, "old", "/work").is_err());
    untouched(&rig, &ids);
}

#[test]
fn a_launch_for_a_session_that_is_already_hosted_makes_no_room_at_the_host_limit() {
    let rig = rig();
    let ids = full(&rig);
    let ready: super::super::live::Ready = Box::new(|_, _, _| {});
    let key = Key::Session(ids[0].clone());
    let launched = rig
        .runner
        .inner
        .launch("/work", key, ready, &mut None, None);
    assert!(launched.is_ok_and(|(_, created)| !created));
    untouched(&rig, &ids);
}

#[test]
fn a_working_session_whose_pipe_is_busy_is_never_closed_for_a_remove() {
    let (spawner, open) = gated("_notchling/queue");
    let rig = rig_built(spawner, long_close(), Duration::from_millis(100));
    let (id, host) = started(&rig);
    assert_eq!(say(&rig, &id, "go", "o1", Delivery::Queue), Route::Prompt);
    std::thread::scope(|s| {
        let queued = s.spawn(|| {
            rig.runner
                .prompt(&id, "/work", "more", "o2", Delivery::Queue)
        });
        until("the queued prompt", || {
            !host.requests("_notchling/queue").is_empty()
        });
        assert_eq!(rig.runner.close_unless_working(&id), Some(false));
        assert!(rig.runner.is_working(&id));
        assert!(!host.killed());
        open.send(()).unwrap();
        assert_eq!(queued.join().unwrap(), Ok(Route::Queue));
    });
    assert!(!host.input_closed());
    host.die(None);
}

#[test]
fn an_idle_session_whose_pipe_stays_busy_is_stopped_for_a_remove() {
    let (spawner, open) = gated("session/set_config_option");
    let rig = rig_built(spawner, long_close(), Duration::from_millis(100));
    let (id, host) = started(&rig);
    std::thread::scope(|s| {
        let setting = s.spawn(|| rig.runner.set_option(&id, "model", "b"));
        until("the option request", || {
            !host.requests("session/set_config_option").is_empty()
        });
        assert_eq!(rig.runner.close_unless_working(&id), Some(true));
        assert!(host.killed());
        assert!(!rig.runner.is_open(&id));
        open.send(()).unwrap();
        assert!(setting.join().unwrap().is_err());
    });
}
