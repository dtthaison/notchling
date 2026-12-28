#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use crate::checks_gate::GateLink;
use crate::checks_ops::ChecksOps;
use crate::op_group::OpGroup;
use notchling_engine::sessions::Agent;
use notchling_local_api::{ops, Caller, ClientKind, Tier};
#[cfg(target_os = "macos")]
use notchling_work::checks::turn_end::{Ended, TurnTool};
use notchling_work::checks::warm::{Event, WarmStore, WarmWatch, MIN_STOPS, QUIET_MS};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(target_os = "macos")]
use std::time::{Duration, Instant};

const NOW: i64 = 1_765_400_000_000;
const MARKER: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"marker","run":["/bin/ls","fixed"]}]}},"env":{"pass":["PATH"]}}"#;
#[cfg(target_os = "macos")]
const SLOW: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":60,"steps":[{"id":"slow","run":["/bin/sleep","30"]}]}},"env":{"pass":["PATH"]}}"#;
const META: &str = r#"{"timestamp":"2026-12-10T08:00:00Z","type":"session_meta","payload":{"id":"c1","cwd":"/work/app"}}"#;
#[cfg(target_os = "macos")]
const DEADLINE: Duration = Duration::from_secs(20);

fn app() -> Caller {
    Caller {
        tier: Tier::App,
        client: ClientKind::App,
        peer: None,
        pid: None,
    }
}

struct Rig {
    pub dir: PathBuf,
    checks: Arc<ChecksOps>,
    acting: Arc<AtomicBool>,
    pub clock: Arc<AtomicI64>,
    tree: Arc<Mutex<Option<String>>>,
    rollout: PathBuf,
}

fn rig(name: &str, config: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("nl-checks-warm-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("project").join(".notchling")).ok();
    std::fs::create_dir_all(dir.join("data")).ok();
    let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
    std::fs::write(
        dir.join("project").join(".notchling").join("checks.json"),
        config,
    )
    .ok();
    let clock = Arc::new(AtomicI64::new(NOW));
    let c = clock.clone();
    let checks = ChecksOps::with_data(
        Arc::new(move || c.load(Ordering::SeqCst)),
        Some(&dir.join("data")),
        None,
    );
    let acting = Arc::new(AtomicBool::new(true));
    let a = acting.clone();
    checks.link_gate(GateLink {
        acting: Arc::new(move || a.load(Ordering::SeqCst)),
        peer: Arc::new(|_, _| false),
    });
    let tree = Arc::new(Mutex::new(Some("t1".to_string())));
    let t = tree.clone();
    checks.link_tree(Arc::new(move |_| {
        t.lock()
            .unwrap()
            .clone()
            .map(crate::checks_gate_run::TreeState::fake)
    }));
    let rollout = dir.join("rollout-c1.jsonl");
    std::fs::write(&rollout, format!("{META}\n")).unwrap();
    Rig {
        dir,
        checks,
        acting,
        clock,
        tree,
        rollout,
    }
}

impl Rig {
    fn project(&self) -> String {
        self.dir.join("project").display().to_string()
    }

    fn set(&self, args: Value) -> Result<Value, notchling_local_api::ApiError> {
        let mut body = json!({"path": self.project()});
        if let (Some(body), Some(extra)) = (body.as_object_mut(), args.as_object()) {
            body.extend(extra.clone());
        }
        self.checks.call(&app(), ops::CHECKS_GATE_SET, &body)
    }

    fn row(&self) -> Value {
        self.checks
            .call(
                &app(),
                ops::CHECKS_GATE_STATUS,
                &json!({"path": self.project()}),
            )
            .unwrap()["projects"][0]
            .clone()
    }

    fn agents(&self) -> Vec<Agent> {
        let mut agent =
            notchling_engine::tools::codex::list::session(&self.rollout).expect("a codex row");
        agent.cwd = self.project();
        vec![agent]
    }

    fn tick(&self, watch: &mut WarmWatch) -> Vec<String> {
        self.checks.warm_tick(watch, &|| self.agents())
    }

    fn write(&self) {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&self.rollout)
            .unwrap();
        std::io::Write::write_all(&mut file, b"{\"type\":\"event_msg\"}\n").unwrap();
    }

    fn later(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }

    fn edit_then_quiet(&self, watch: &mut WarmWatch) -> Vec<String> {
        self.write();
        assert!(self.tick(watch).is_empty());
        self.later(QUIET_MS);
        self.tick(watch)
    }

    fn running(&self) -> bool {
        self.checks
            .gate
            .runs
            .by_project
            .lock()
            .unwrap()
            .get(&self.project())
            .is_some_and(|r| !r.finished())
    }

    #[cfg(target_os = "macos")]
    fn turn_end(&self) -> Value {
        self.checks
            .turn_ended(
                &Ended {
                    row: "codex:c1".to_string(),
                    tool: TurnTool::Codex,
                    cwd: self.project(),
                    aborted: false,
                },
                Duration::from_secs(30),
            )
            .unwrap()
    }

    fn stats(&self) -> notchling_work::checks::warm::WarmStats {
        WarmStore::new(&self.dir.join("data"))
            .stats(&self.project())
            .unwrap_or_default()
    }
}

#[test]
fn no_session_scan_until_a_project_turns_warm_start_on() {
    let r = rig("noscan", MARKER);
    let scans = AtomicUsize::new(0);
    let agents = || {
        scans.fetch_add(1, Ordering::SeqCst);
        r.agents()
    };
    let mut watch = WarmWatch::default();
    r.checks.warm_tick(&mut watch, &agents);
    r.set(json!({"on": true})).unwrap();
    r.checks.warm_tick(&mut watch, &agents);
    assert_eq!(scans.load(Ordering::SeqCst), 0);
    r.set(json!({"warmStart": true})).unwrap();
    r.checks.warm_tick(&mut watch, &agents);
    assert_eq!(scans.load(Ordering::SeqCst), 1);
    r.acting.store(false, Ordering::SeqCst);
    r.checks.warm_tick(&mut watch, &agents);
    assert_eq!(scans.load(Ordering::SeqCst), 1);
    r.acting.store(true, Ordering::SeqCst);
    r.set(json!({"on": false})).unwrap();
    r.checks.warm_tick(&mut watch, &agents);
    assert_eq!(scans.load(Ordering::SeqCst), 1);
}

#[test]
fn warm_start_is_set_per_project_and_shown_in_the_status() {
    let r = rig("set", MARKER);
    assert_eq!(r.row()["warmStart"], json!(false));
    assert!(r.set(json!({"warmStart": "yes"})).is_err());
    let row = r.set(json!({"on": true, "warmStart": true})).unwrap();
    assert_eq!(row["project"]["warmStart"], json!(true));
    assert_eq!(r.row()["warmStart"], json!(true));
    assert!(r.row().get("warm").is_none());
    r.set(json!({"on": false})).unwrap();
    assert_eq!(r.row()["warmStart"], json!(true));
    r.set(json!({"warmStart": false})).unwrap();
    assert_eq!(r.row()["warmStart"], json!(false));
}

#[test]
fn the_hit_rate_shows_only_after_enough_stops() {
    let r = rig("rate", MARKER);
    let store = WarmStore::new(&r.dir.join("data"));
    for _ in 0..MIN_STOPS - 1 {
        store.record(&r.project(), Event::Ready).unwrap();
    }
    let warm = r.row()["warm"].clone();
    assert_eq!(warm["ready"], json!(MIN_STOPS - 1));
    assert!(warm.get("hitRate").is_none(), "{warm}");
    store.record(&r.project(), Event::Missed).unwrap();
    assert_eq!(r.row()["warm"]["hitRate"], json!(80));
}

#[test]
fn a_stop_with_no_warm_run_counts_a_miss_but_an_unchanged_or_treeless_one_counts_nothing() {
    let r = rig("miss", MARKER);
    r.set(json!({"on": true})).unwrap();
    r.checks.warm_stop("s1", &r.project(), Some("t1"));
    assert_eq!(r.stats().missed, 1);
    r.checks.warm_stop("s1", &r.project(), None);
    r.checks.gate.book.lock().unwrap().passed_at("s1", "t1");
    r.checks.warm_stop("s1", &r.project(), Some("t1"));
    assert_eq!(r.stats().missed, 1);
}

#[cfg(target_os = "macos")]
fn approve(r: &Rig) {
    let config = r
        .checks
        .call(
            &app(),
            ops::CHECKS_CONFIG_GET,
            &json!({"path": r.project()}),
        )
        .unwrap();
    let hash = config["sets"][0]["hash"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    r.checks
        .call(
            &app(),
            ops::CHECKS_CONFIG_APPROVE,
            &json!({"path": r.project(), "set": "fast", "hash": hash}),
        )
        .unwrap();
}

#[cfg(target_os = "macos")]
fn until(what: &str, done: impl Fn() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < DEADLINE, "{what} took too long");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_quiet_session_starts_one_warm_run_and_the_turn_end_finds_it_ready() {
    let r = rig("ready", MARKER);
    r.set(json!({"on": true, "warmStart": true})).unwrap();
    approve(&r);
    let mut watch = WarmWatch::default();
    assert!(r.tick(&mut watch).is_empty());
    assert_eq!(r.edit_then_quiet(&mut watch), vec![r.project()]);
    until("the warm run", || !r.running());
    assert!(r.edit_then_quiet(&mut watch).is_empty());
    let started = Instant::now();
    let reply = r.turn_end();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(reply["gate"]["verdict"], "block", "{reply}");
    let stats = r.stats();
    assert_eq!((stats.started, stats.ready, stats.missed), (1, 1, 0));
    assert_eq!(r.row()["warm"]["started"], json!(1));
}

#[cfg(target_os = "macos")]
#[test]
fn a_newer_edit_cancels_the_warm_run() {
    let r = rig("cancel", SLOW);
    r.set(json!({"on": true, "warmStart": true})).unwrap();
    approve(&r);
    let mut watch = WarmWatch::default();
    r.tick(&mut watch);
    assert_eq!(r.edit_then_quiet(&mut watch), vec![r.project()]);
    assert!(r.running());
    *r.tree.lock().unwrap() = Some("t2".to_string());
    let started = Instant::now();
    r.write();
    assert!(r.tick(&mut watch).is_empty());
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(!r.running());
    let stats = r.stats();
    assert_eq!((stats.started, stats.cancelled), (1, 1));
    assert!(r.checks.sets.last_run(&r.project(), "fast").is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn a_stop_on_a_newer_tree_cancels_the_stale_warm_run_and_counts_a_miss() {
    let r = rig("stale", SLOW);
    r.set(json!({"on": true, "warmStart": true})).unwrap();
    approve(&r);
    let mut watch = WarmWatch::default();
    r.tick(&mut watch);
    assert_eq!(r.edit_then_quiet(&mut watch), vec![r.project()]);
    assert!(r.running());
    r.checks.warm_stop("s1", &r.project(), Some("t2"));
    until("the cancelled run", || !r.running());
    let stats = r.stats();
    assert_eq!((stats.cancelled, stats.missed), (1, 1));
}

#[cfg(target_os = "macos")]
#[test]
fn a_warm_run_that_could_not_run_is_dropped_and_the_turn_end_runs_its_own() {
    let r = rig("failed", MARKER);
    r.set(json!({"on": true, "warmStart": true})).unwrap();
    let mut watch = WarmWatch::default();
    r.tick(&mut watch);
    assert_eq!(r.edit_then_quiet(&mut watch), vec![r.project()]);
    until("the warm run", || !r.running());
    approve(&r);
    let reply = r.turn_end();
    assert_eq!(reply["gate"]["verdict"], "block", "{reply}");
    let stats = r.stats();
    assert_eq!((stats.started, stats.ready, stats.missed), (0, 0, 1));
}

#[test]
fn watcher_uses_the_claude_hook_id_and_antigravity_summary_time() {
    let r = rig("tools", MARKER);
    let mut claude = r.agents().remove(0);
    claude.id = "job:42".into();
    claude.target = notchling_engine::sessions::AgentTarget::Job("42".into());
    let transcript = r.dir.join("s1.jsonl");
    std::fs::write(&transcript, "{}\n").unwrap();
    claude.transcript_path = Some(transcript.display().to_string());
    let agy = crate::every_session::agy_agent(&notchling_engine::tools::agy::summaries::Row {
        id: "a1".into(),
        title: String::new(),
        folder: r.project(),
        modified: 42.0,
        running: true,
        steps: None,
    });
    let seen = super::seen_of(&[claude, agy]);
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].row, "s1");
    assert_eq!(
        (seen[1].row.as_str(), seen[1].modified_ms),
        ("agy:a1", 42_000)
    );
}

#[test]
fn pausing_a_session_disarms_an_already_pending_warm_start() {
    let r = rig("pause", MARKER);
    r.set(json!({"on": true, "warmStart": true})).unwrap();
    let mut watch = WarmWatch::default();
    r.tick(&mut watch);
    r.write();
    r.tick(&mut watch);
    r.checks.gate_pause(&json!({"session":"codex:c1"})).unwrap();
    r.later(QUIET_MS);
    assert!(r.tick(&mut watch).is_empty());
    assert_eq!(watch.watched(), 0);
    r.checks
        .gate_pause(&json!({"session":"codex:c1","paused":false}))
        .unwrap();
    assert!(r.tick(&mut watch).is_empty());
    assert_eq!(watch.watched(), 1);
}
