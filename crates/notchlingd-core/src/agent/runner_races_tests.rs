use super::tests::{home, pick, responder, shut, until, Dir, Keys, A};
use super::*;
use crate::acting_ops_tests::FakeRoom;
use notchling_engine::tools::acp::fake::{FakeHandle, FakeSpawner, Responder};
use notchling_engine::tools::notchling_agent::remove as agent_remove;
use notchling_engine::tools::notchling_agent::Delivery;
use std::fmt::Debug;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};

const WAIT: Duration = Duration::from_secs(10);
const SOON: Duration = Duration::from_secs(1);

struct Stop {
    armed: AtomicBool,
    reached: (Mutex<Sender<()>>, Mutex<Receiver<()>>),
    go: (Mutex<Sender<()>>, Mutex<Receiver<()>>),
}

impl Stop {
    fn new() -> Arc<Stop> {
        let (reached, go) = (channel(), channel());
        Arc::new(Stop {
            armed: AtomicBool::new(false),
            reached: (Mutex::new(reached.0), Mutex::new(reached.1)),
            go: (Mutex::new(go.0), Mutex::new(go.1)),
        })
    }

    fn arm(&self) {
        self.armed.store(true, Ordering::SeqCst);
    }

    fn pass(&self) {
        if self.armed.swap(false, Ordering::SeqCst) {
            let _ = self.reached.0.lock().unwrap().send(());
            let _ = self.go.1.lock().unwrap().recv_timeout(WAIT);
        }
    }

    fn wait(&self) {
        let reached = self.reached.1.lock().unwrap().recv_timeout(WAIT);
        reached.expect("the stop was never reached");
    }

    fn go(&self) {
        let _ = self.go.0.lock().unwrap().send(());
    }
}

struct Staged {
    keys: Keys,
    at_release: Arc<Stop>,
    at_record: Arc<Stop>,
    recorded: AtomicUsize,
    unstarted: AtomicUsize,
}

impl KeySource for Staged {
    fn release(&self, endpoint: &str, folder: &str) -> Result<Option<Key>, ApiError> {
        let key = self.keys.release(endpoint, folder);
        self.at_release.pass();
        key
    }

    fn record(&self, _: &str, _: &Key, _: &str) -> bool {
        self.recorded.fetch_add(1, Ordering::SeqCst);
        self.at_record.pass();
        true
    }

    fn unstarted(&self, _: &str, _: &Key, _: &str) {
        self.unstarted.fetch_add(1, Ordering::SeqCst);
    }
}

struct Gated {
    inner: Arc<FakeSpawner>,
    at_spawn: Arc<Stop>,
}

impl Spawner for Gated {
    fn spawn(&self, program: &str, args: &[String], folder: &str) -> Result<Spawned, String> {
        self.spawn_with_env(program, args, folder, &[])
    }

    fn spawn_with_env(
        &self,
        program: &str,
        args: &[String],
        folder: &str,
        env: &[(String, String)],
    ) -> Result<Spawned, String> {
        self.at_spawn.pass();
        self.inner.spawn_with_env(program, args, folder, env)
    }
}

struct Bench {
    hosts: Arc<AgentHosts>,
    acting: Arc<Acting>,
    spawner: Arc<FakeSpawner>,
    keys: Arc<Staged>,
    at_spawn: Arc<Stop>,
    dir: Dir,
}

impl Drop for Bench {
    fn drop(&mut self) {
        shut(&self.hosts, &self.spawner);
    }
}

impl Bench {
    fn off(&self) {
        let began = Instant::now();
        self.acting.set(false);
        self.hosts.acting_off();
        assert!(began.elapsed() < SOON, "turning acting off waited");
    }

    fn off_and_on(&self) {
        self.off();
        self.acting.set(true);
    }

    fn released(&self) -> usize {
        self.keys.keys.calls.lock().unwrap().len()
    }

    fn count(&self, counter: &AtomicUsize) -> usize {
        counter.load(Ordering::SeqCst)
    }

    fn say(&self, text: &str, outbox: &str) {
        let runner = &self.hosts.runner;
        let sent = runner.prompt(A, "/work/demo", text, outbox, Delivery::Queue);
        sent.unwrap();
    }

    fn last(&self) -> FakeHandle {
        self.spawner.spawned().pop().expect("no child was spawned")
    }

    fn unheard(&self) {
        let host = self.last();
        assert!(host.killed(), "the child was left alive");
        assert!(host.written().is_empty(), "{:?}", host.written());
        assert!(self.hosts.hosts().is_empty());
        assert!(!self.hosts.is_open(A));
    }
}

fn quick() -> Timing {
    Timing {
        kill_after: 0.05,
        ..Timing::default()
    }
}

fn brief() -> Timing {
    Timing {
        load: 3.0,
        kill_after: 3.0,
        ..Timing::default()
    }
}

fn bench(spawner: FakeSpawner, timing: Timing) -> Bench {
    let dir = home();
    let acting = Arc::new(Acting::in_memory(true));
    let spawner = Arc::new(spawner);
    let at_spawn = Stop::new();
    let keys = Arc::new(Staged {
        keys: Keys {
            calls: Mutex::new(Vec::new()),
            give: true,
        },
        at_release: Stop::new(),
        at_record: Stop::new(),
        recorded: AtomicUsize::new(0),
        unstarted: AtomicUsize::new(0),
    });
    let hosts = AgentHosts::new(
        acting.clone(),
        Arc::new(FakeRoom::default()),
        Arc::new(Gated {
            inner: spawner.clone(),
            at_spawn: at_spawn.clone(),
        }),
        keys.clone(),
        HostSetup {
            home: dir.0.join("agent"),
            trash: dir.0.join("trash"),
            binary: Some("/fake/notchling".into()),
            timing,
        },
    );
    Bench {
        hosts,
        acting,
        spawner,
        keys,
        at_spawn,
        dir,
    }
}

fn answering() -> Bench {
    bench(FakeSpawner::with_responder(responder()), quick())
}

fn stale_open(b: &Bench, meanwhile: impl FnOnce()) -> ApiError {
    let lock = b.hosts.session_lock(A);
    let held = lock.lock().unwrap();
    std::thread::scope(|s| {
        let stale = s.spawn(|| b.hosts.open(A));
        until("the open to wait for the session", || {
            Arc::strong_count(&lock) >= 3
        });
        b.off_and_on();
        meanwhile();
        drop(held);
        stale.join().unwrap().unwrap_err()
    })
}

#[test]
fn an_open_admitted_before_acting_went_off_and_on_never_closes_the_newer_host() {
    let b = answering();
    let refused = stale_open(&b, || {
        b.hosts.runner.open(A, "/work/demo").unwrap();
        b.say("hello", "o1");
        until("working", || b.hosts.is_working(A));
    });
    assert_eq!(refused.code, ErrorCode::Forbidden);
    let newer = b.last();
    assert!(b.hosts.is_working(A));
    assert!(!newer.input_closed() && !newer.killed());
    assert_eq!(b.spawner.calls().len(), 1);
}

#[test]
fn an_open_admitted_before_acting_went_off_and_on_releases_no_key_and_spawns_nothing() {
    let b = answering();
    let refused = stale_open(&b, || {});
    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert_eq!(b.released(), 0);
    assert!(b.spawner.calls().is_empty());
    assert!(!b.hosts.is_open(A));
}

#[test]
fn acting_going_off_and_on_while_a_key_is_released_gives_it_to_no_child_and_notes_it() {
    let b = answering();
    b.keys.at_release.arm();
    let refused = std::thread::scope(|s| {
        let starting = s.spawn(|| b.hosts.start("/work", &pick()));
        b.keys.at_release.wait();
        b.off_and_on();
        b.keys.at_release.go();
        starting.join().unwrap().unwrap_err()
    });
    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert_eq!(b.released(), 1);
    assert_eq!(b.count(&b.keys.recorded), 0);
    assert_eq!(b.count(&b.keys.unstarted), 1);
    assert!(b.spawner.calls().is_empty());
    assert!(b.hosts.hosts().is_empty());
}

#[test]
fn acting_going_off_while_the_use_of_a_key_is_recorded_spawns_nothing_and_notes_it() {
    let b = answering();
    b.keys.at_record.arm();
    let refused = std::thread::scope(|s| {
        let opening = s.spawn(|| b.hosts.open(A));
        b.keys.at_record.wait();
        b.off();
        b.keys.at_record.go();
        opening.join().unwrap().unwrap_err()
    });
    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert_eq!(b.count(&b.keys.recorded), 1);
    assert_eq!(b.count(&b.keys.unstarted), 1);
    assert!(b.spawner.calls().is_empty());
    assert!(!b.hosts.is_open(A));
}

fn off_during_the_spawn<T: Debug + Send>(
    b: &Bench,
    call: impl FnOnce() -> Result<T, ApiError> + Send,
) {
    b.at_spawn.arm();
    let refused = std::thread::scope(|s| {
        let calling = s.spawn(call);
        b.at_spawn.wait();
        b.off();
        let began = Instant::now();
        b.at_spawn.go();
        let refused = calling.join().unwrap().unwrap_err();
        assert!(began.elapsed() < SOON, "the caller waited for the child");
        refused
    });
    assert_eq!(refused.code, ErrorCode::Forbidden);
    b.unheard();
}

#[test]
fn a_child_spawned_across_acting_off_is_killed_unheard_and_the_start_returns_at_once() {
    let b = bench(FakeSpawner::new(), brief());
    off_during_the_spawn(&b, || b.hosts.start("/work", &pick()));
}

#[test]
fn a_child_spawned_across_acting_off_is_killed_unheard_and_the_open_is_refused() {
    let b = bench(FakeSpawner::new(), brief());
    off_during_the_spawn(&b, || b.hosts.open(A));
}

fn off_before_the_close<T: Debug + Send>(
    b: &Bench,
    call: impl FnOnce() -> Result<T, ApiError> + Send,
) {
    b.at_spawn.arm();
    let refused = std::thread::scope(|s| {
        let calling = s.spawn(call);
        b.at_spawn.wait();
        b.acting.set(false);
        b.at_spawn.go();
        calling.join().unwrap().unwrap_err()
    });
    assert_eq!(refused.code, ErrorCode::Forbidden);
    b.hosts.acting_off();
    until("no host open", || b.hosts.hosts().is_empty());
    assert!(b.last().input_closed());
}

#[test]
fn a_start_that_ends_after_acting_went_off_and_before_the_hosts_are_closed_is_refused() {
    let b = answering();
    off_before_the_close(&b, || b.hosts.start("/work", &pick()));
}

#[test]
fn an_open_that_ends_after_acting_went_off_and_before_the_hosts_are_closed_is_refused() {
    let b = answering();
    off_before_the_close(&b, || b.hosts.open(A));
}

#[test]
fn acting_going_off_wakes_a_start_that_waits_for_its_child() {
    let b = bench(FakeSpawner::new(), brief());
    let refused = std::thread::scope(|s| {
        let starting = s.spawn(|| b.hosts.start("/work", &pick()));
        until("the child to be asked", || {
            let hosts = b.spawner.spawned();
            hosts.first().is_some_and(|h| !h.written().is_empty())
        });
        let began = Instant::now();
        b.off();
        let refused = starting.join().unwrap().unwrap_err();
        assert!(began.elapsed() < SOON, "the start waited for the child");
        refused
    });
    assert_eq!(refused.code, ErrorCode::Forbidden);
    assert!(b.last().killed());
    assert!(b.hosts.hosts().is_empty());
}

#[test]
fn two_opens_of_one_session_spawn_one_host_and_release_the_key_once() {
    let b = answering();
    b.at_spawn.arm();
    let lock = b.hosts.session_lock(A);
    std::thread::scope(|s| {
        let first = s.spawn(|| b.hosts.open(A));
        b.at_spawn.wait();
        let second = s.spawn(|| b.hosts.open(A));
        until("the second open to wait", || Arc::strong_count(&lock) >= 4);
        b.at_spawn.go();
        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
    });
    assert_eq!(b.spawner.calls().len(), 1, "one process");
    assert_eq!(b.released(), 1, "one release");
    assert!(b.hosts.is_open(A));
}

#[test]
fn a_session_being_removed_cannot_be_opened_until_the_remove_is_done() {
    let b = answering();
    let lock = b.hosts.session_lock(A);
    std::thread::scope(|s| {
        let removed = b.hosts.removing(A, || {
            let opening = s.spawn(|| b.hosts.open(A));
            until("the open to wait", || Arc::strong_count(&lock) >= 4);
            assert!(b.spawner.calls().is_empty(), "opened mid-remove");
            let home = b.dir.0.join("agent");
            let trash = b.dir.0.join("trash");
            agent_remove::remove_by_lock(&home, &trash, A, &|_| false).unwrap();
            opening
        });
        assert!(removed.unwrap().join().unwrap().is_err());
    });
    assert!(b.spawner.calls().is_empty());
}

#[test]
fn a_panic_inside_an_endpoint_scope_does_not_leave_the_endpoint_set() {
    let caught = std::panic::catch_unwind(|| {
        endpoint_scope(Some("gpu".to_string()), || panic!("boom"));
    });
    assert!(caught.is_err());
    assert_eq!(ENDPOINT.with(|e| e.borrow().clone()), None);
}

#[test]
fn removing_a_working_session_whose_pipe_is_busy_is_refused_at_once_and_leaves_it_running() {
    let at_queue = Stop::new();
    let (good, stop) = (responder(), at_queue.clone());
    let wrapped: Responder = Arc::new(move |message: &Value, host: &FakeHandle| {
        if message["method"] == "_notchling/queue" {
            stop.pass();
        }
        good(message, host);
    });
    let b = bench(FakeSpawner::with_responder(wrapped), quick());
    b.hosts.open(A).unwrap();
    b.say("hello", "o1");
    until("working", || b.hosts.is_working(A));
    at_queue.arm();
    std::thread::scope(|s| {
        let queued = s.spawn(|| b.say("more", "o2"));
        at_queue.wait();
        let began = Instant::now();
        let refused = b.hosts.close_for_remove(A).unwrap_err();
        assert!(began.elapsed() < SOON, "the remove waited for the pipe");
        assert!(refused.message.contains("still running"), "{refused:?}");
        assert!(b.hosts.is_working(A));
        at_queue.go();
        queued.join().unwrap();
    });
    let host = b.last();
    assert!(!host.killed() && !host.input_closed());
}

#[test]
fn a_session_whose_turn_just_ended_is_removed() {
    let b = answering();
    b.hosts.open(A).unwrap();
    b.say("hello", "o1");
    let host = b.last();
    until("the prompt", || !host.requests("session/prompt").is_empty());
    let prompt = host.requests("session/prompt").remove(0);
    host.push(&json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}));
    until("the turn to end", || !b.hosts.is_working(A));
    let began = Instant::now();
    b.hosts.close_for_remove(A).unwrap();
    assert!(began.elapsed() < SOON);
    assert!(!b.hosts.is_open(A));
    assert!(host.input_closed());
}

fn test_outbox_for_runner() -> Arc<OutboxOps> {
    let store = Arc::new(notchling_engine::outbox::OutboxStore::in_memory_for_tests());
    let roots = notchling_engine::sessions::Roots {
        main_dir: PathBuf::from("test-main"),
        lanes_file: PathBuf::from("test-lanes"),
    };
    Arc::new(OutboxOps::new(
        store,
        Arc::new(Mutex::new(json!([]))),
        roots,
        Arc::new(Acting::in_memory(true)),
        Arc::new(FakeRoom::default()),
        None,
    ))
}

#[test]
fn a_stop_made_while_a_prompt_or_an_open_waits_for_the_session_stays() {
    for opens in [false, true] {
        let b = answering();
        let outbox = test_outbox_for_runner();
        b.hosts.attach_outbox(outbox.clone());
        let row = format!("{ROW_PREFIX}{A}");
        let first = outbox
            .store()
            .record_stop(
                &row,
                10,
                crate::control_stops::StopBy::User {
                    via: Some("app".into()),
                },
            )
            .unwrap();
        let lock = b.hosts.session_lock(A);
        let held = lock.lock().unwrap();
        let hosts = b.hosts.clone();
        let sending = std::thread::spawn(move || {
            if opens {
                hosts.open(A)
            } else {
                hosts.prompt(A, "hi", "o1", Delivery::Queue).map(|_| ())
            }
        });
        let deadline = Instant::now() + WAIT;
        while Arc::strong_count(&lock) < 3 {
            assert!(
                Instant::now() < deadline,
                "opens {opens}: never reached the session lock"
            );
            std::thread::yield_now();
        }
        let second = outbox
            .store()
            .record_stop(
                &row,
                20,
                crate::control_stops::StopBy::User {
                    via: Some("phone".into()),
                },
            )
            .unwrap();
        assert_ne!(second.seq, first.seq);
        drop(held);
        let _ = sending.join().unwrap();
        assert_eq!(
            outbox.store().stop_record(&row).unwrap(),
            Some(second),
            "opens {opens}: the stop recorded while it waited is gone"
        );
    }
}

#[test]
fn compact_never_clears_a_users_stop() {
    let plain = responder();
    let answer: Responder = Arc::new(move |message: &Value, host: &FakeHandle| {
        let (Some(method), Some(id)) = (message["method"].as_str(), message.get("id")) else {
            return;
        };
        match method {
            "initialize" => host.push(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {"agentCapabilities": {"_meta": {"notchling": {"compact": true}}}}
            })),
            "session/compact" => host.push(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {"compacted": true}
            })),
            _ => plain(message, host),
        }
    });
    let b = bench(FakeSpawner::with_responder(answer), quick());
    let outbox = test_outbox_for_runner();
    b.hosts.attach_outbox(outbox.clone());
    let row = format!("{ROW_PREFIX}{A}");
    let user_stop = outbox
        .store()
        .record_stop(
            &row,
            10,
            crate::control_stops::StopBy::User {
                via: Some("app".into()),
            },
        )
        .unwrap();
    b.hosts.compact(A, "").unwrap();
    assert_eq!(
        outbox.store().stop_record(&row).unwrap(),
        Some(user_stop),
        "compact on a closed session must not clear a user stop"
    );
}
