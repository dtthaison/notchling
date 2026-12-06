use super::tests::{responder, rig_with, until, Keys, A};
use super::*;
use crate::acting_ops_tests::FakeRoom;
use notchling_engine::tools::acp::fake::FakeSpawner;
use notchling_engine::tools::notchling_agent::remove as agent_remove;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

struct Flip {
    inner: Arc<FakeSpawner>,
    acting: Arc<Acting>,
    hosts: Arc<OnceLock<Arc<AgentHosts>>>,
    delay: Duration,
    fired: AtomicBool,
    off_done: Arc<AtomicBool>,
}

impl Spawner for Flip {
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
        std::thread::sleep(self.delay);
        let spawned = self.inner.spawn_with_env(program, args, folder, env);
        if self.delay.is_zero() && !self.fired.swap(true, Ordering::SeqCst) {
            self.acting.set(false);
            if let Some(hosts) = self.hosts.get().cloned() {
                let done = self.off_done.clone();
                std::thread::spawn(move || {
                    hosts.acting_off();
                    done.store(true, Ordering::SeqCst);
                });
            }
            let end = Instant::now() + Duration::from_millis(300);
            while !self.off_done.load(Ordering::SeqCst) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        spawned
    }
}

struct Built {
    hosts: Arc<AgentHosts>,
    spawner: Arc<FakeSpawner>,
    keys: Arc<Keys>,
    acting: Arc<Acting>,
    dir: super::tests::Dir,
}

fn build(delay: Duration) -> Built {
    let base = rig_with(Arc::new(Acting::in_memory(true)), true);
    let spawner = Arc::new(FakeSpawner::with_responder(responder()));
    let keys = Arc::new(Keys {
        calls: Mutex::new(Vec::new()),
        give: true,
    });
    let cell = Arc::new(OnceLock::new());
    let flip = Arc::new(Flip {
        inner: spawner.clone(),
        acting: base.acting.clone(),
        hosts: cell.clone(),
        delay,
        fired: AtomicBool::new(false),
        off_done: Arc::new(AtomicBool::new(false)),
    });
    let hosts = AgentHosts::new(
        base.acting.clone(),
        Arc::new(FakeRoom::default()),
        flip,
        keys.clone(),
        HostSetup {
            home: base.dir.0.join("agent"),
            trash: base.dir.0.join("trash"),
            binary: Some("/fake/notchling".into()),
            timing: Timing {
                kill_after: 0.05,
                ..Timing::default()
            },
        },
    );
    let _ = cell.set(hosts.clone());
    Built {
        hosts,
        spawner,
        keys,
        acting: base.acting.clone(),
        dir: base.dir,
    }
}

#[test]
fn acting_turned_off_during_a_start_leaves_no_host_open() {
    let b = build(Duration::ZERO);
    let _ = b.hosts.start("/work", &super::tests::pick());
    assert!(!b.acting.is_on());
    until("no host open", || b.hosts.hosts().is_empty());
    assert!(b.hosts.start("/work", &super::tests::pick()).is_err());
}

#[test]
fn acting_turned_off_during_an_open_leaves_no_host_open() {
    let b = build(Duration::ZERO);
    let _ = b.hosts.open(A);
    assert!(!b.acting.is_on());
    until("the host to close", || !b.hosts.is_open(A));
}

#[test]
fn two_opens_of_one_session_spawn_one_host_and_release_the_key_once() {
    let b = build(Duration::from_millis(250));
    let (h1, h2) = (b.hosts.clone(), b.hosts.clone());
    let first = std::thread::spawn(move || h1.open(A));
    let second = std::thread::spawn(move || h2.open(A));
    first.join().unwrap().unwrap();
    second.join().unwrap().unwrap();
    assert_eq!(b.spawner.calls().len(), 1, "one process");
    assert_eq!(b.keys.calls.lock().unwrap().len(), 1, "one release");
    assert!(b.hosts.is_open(A));
    drop(b.dir);
}

#[test]
fn a_session_being_removed_cannot_be_opened_until_the_remove_is_done() {
    let b = build(Duration::from_millis(1));
    let hosts = b.hosts.clone();
    let opened = Arc::new(Mutex::new(None));
    let seen = opened.clone();
    let removed = b
        .hosts
        .removing(A, || {
            let h = hosts.clone();
            let t = std::thread::spawn(move || {
                let r = h.open(A);
                *seen.lock().unwrap() = Some(r.is_ok());
            });
            std::thread::sleep(Duration::from_millis(200));
            assert!(opened.lock().unwrap().is_none(), "opened mid-remove");
            assert!(b.spawner.calls().is_empty());
            let home = b.dir.0.join("agent");
            let trash = b.dir.0.join("trash");
            agent_remove::remove_by_lock(&home, &trash, A, &|_| false).unwrap();
            t
        })
        .unwrap();
    removed.join().unwrap();
    assert_eq!(*opened.lock().unwrap(), Some(false));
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

struct Hold {
    inner: Arc<FakeSpawner>,
    entered: Arc<AtomicBool>,
    release: Mutex<std::sync::mpsc::Receiver<()>>,
}

impl Spawner for Hold {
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
        self.entered.store(true, Ordering::SeqCst);
        let _ = self
            .release
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(20));
        self.inner.spawn_with_env(program, args, folder, env)
    }
}

struct Held {
    hosts: Arc<AgentHosts>,
    acting: Arc<Acting>,
    entered: Arc<AtomicBool>,
    release: std::sync::mpsc::Sender<()>,
    dir: super::tests::Dir,
}

fn held() -> Held {
    let base = rig_with(Arc::new(Acting::in_memory(true)), false);
    let (release, rx) = std::sync::mpsc::channel();
    let entered = Arc::new(AtomicBool::new(false));
    let hold = Arc::new(Hold {
        inner: Arc::new(FakeSpawner::with_responder(responder())),
        entered: entered.clone(),
        release: Mutex::new(rx),
    });
    let hosts = AgentHosts::new(
        base.acting.clone(),
        Arc::new(FakeRoom::default()),
        hold,
        Arc::new(Keys {
            calls: Mutex::new(Vec::new()),
            give: false,
        }),
        HostSetup {
            home: base.dir.0.join("agent"),
            trash: base.dir.0.join("trash"),
            binary: Some("/fake/notchling".into()),
            timing: Timing {
                kill_after: 0.05,
                ..Timing::default()
            },
        },
    );
    Held {
        hosts,
        acting: base.acting.clone(),
        entered,
        release,
        dir: base.dir,
    }
}

fn off_while_spawning(h: &Held) {
    super::tests::until("the spawn to begin", || h.entered.load(Ordering::SeqCst));
    h.acting.set(false);
    let hosts = h.hosts.clone();
    let done = Arc::new(AtomicBool::new(false));
    let flag = done.clone();
    std::thread::spawn(move || {
        hosts.acting_off();
        flag.store(true, Ordering::SeqCst);
    });
    let end = Instant::now() + Duration::from_secs(5);
    while !done.load(Ordering::SeqCst) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        done.load(Ordering::SeqCst),
        "acting_off waited for a spawn in progress"
    );
}

#[test]
fn acting_off_does_not_wait_for_a_start_that_is_spawning_and_the_start_leaves_no_host() {
    let h = held();
    let hosts = h.hosts.clone();
    let start = std::thread::spawn(move || hosts.start("/work", &super::tests::pick()));
    off_while_spawning(&h);
    h.release.send(()).unwrap();
    let r = start.join().unwrap();
    assert!(r.is_err(), "a start admitted before acting went off");
    super::tests::until("no host open", || h.hosts.hosts().is_empty());
    drop(h.dir);
}

#[test]
fn acting_off_does_not_wait_for_an_open_that_is_spawning_and_the_open_leaves_no_host() {
    let h = held();
    let hosts = h.hosts.clone();
    let open = std::thread::spawn(move || hosts.open(A));
    off_while_spawning(&h);
    h.release.send(()).unwrap();
    let r = open.join().unwrap();
    assert!(r.is_err(), "an open admitted before acting went off");
    super::tests::until("the host to close", || !h.hosts.is_open(A));
    drop(h.dir);
}

#[test]
fn removing_a_session_whose_turn_ends_at_any_moment_never_times_out() {
    for round in 0..4000u32 {
        let r = super::tests::rig(true, false);
        r.hosts.open(A).unwrap();
        super::tests::work(&r, A);
        let host = r.spawner.spawned().pop().unwrap();
        super::tests::until("the prompt", || !host.requests("session/prompt").is_empty());
        let prompt = host.requests("session/prompt").pop().unwrap();
        let ender = std::thread::spawn(move || {
            for _ in 0..(round % 400) * 10 {
                std::hint::spin_loop();
            }
            host.push(&json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}));
        });
        let began = Instant::now();
        let result = r.hosts.close_for_remove(A);
        ender.join().unwrap();
        assert!(
            began.elapsed() < Duration::from_secs(5),
            "round {round} hung: {result:?}"
        );
        if let Err(e) = result {
            assert!(e.message.contains("still running"), "{}", e.message);
        }
    }
}
