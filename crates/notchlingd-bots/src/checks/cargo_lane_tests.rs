use crate::checks_gate::GateLink;
use crate::checks_ops::ChecksOps;
use crate::op_group::OpGroup;
use notchling_local_api::{ops, Caller, ClientKind, OpSpec, Tier};
use notchling_work::checks::config;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

const CARGO: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"test","run":["cargo","test"]}]}},"env":{"pass":["PATH"]}}"#;
const PLAIN: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"fmt","run":["cargo","fmt","--check"]},{"id":"lint","run":["python3","-m","guard","lint"]}]}},"env":{"pass":["PATH"]}}"#;

fn caller(tier: Tier, client: ClientKind) -> Caller {
    Caller {
        tier,
        client,
        peer: None,
        pid: Some(4242),
    }
}

fn app() -> Caller {
    caller(Tier::App, ClientKind::App)
}

fn agent() -> Caller {
    caller(Tier::Agent, ClientKind::Cli)
}

struct Rig {
    pub dir: PathBuf,
    checks: Arc<ChecksOps>,
}

fn rig(name: &str, file: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("nl-cargo-lane-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("feature-tree").join(".notchling")).unwrap();
    std::fs::create_dir_all(dir.join("feature-tree").join("src")).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();
    std::fs::write(
        dir.join("feature-tree")
            .join(".notchling")
            .join("checks.json"),
        file,
    )
    .unwrap();
    let checks = ChecksOps::with_data(Arc::new(|| 7), Some(&dir.join("data")), None);
    checks.link_gate(GateLink {
        acting: Arc::new(|| true),
        peer: Arc::new(|_, _| true),
    });
    checks.link_cargo_limit(Arc::new(|| 1));
    checks.sets.sandbox.store(true, Ordering::SeqCst);
    Rig { dir, checks }
}

impl Rig {
    fn project(&self) -> PathBuf {
        self.dir.join("feature-tree")
    }

    fn call(&self, who: &Caller, op: &str, args: Value) -> Value {
        self.checks.call(who, op, &args).unwrap()
    }

    fn approve_and_turn_on(&self) {
        let path = self.project().display().to_string();
        let config = self.call(&app(), ops::CHECKS_CONFIG_GET, json!({"path": path}));
        let hash = config["sets"][0]["hash"].as_str().unwrap().to_string();
        self.call(
            &app(),
            ops::CHECKS_CONFIG_APPROVE,
            json!({"path": path, "set": "fast", "hash": hash}),
        );
        self.call(
            &app(),
            ops::CHECKS_GATE_SET,
            json!({"path": path, "on": true}),
        );
    }

    fn stop(&self, wait_ms: u64) -> Value {
        let hook = caller(Tier::Agent, ClientKind::Hook);
        self.call(
            &hook,
            ops::CHECKS_GATE_REQUEST,
            json!({
                "event": {
                    "hook_event_name": "Stop",
                    "session_id": "s1",
                    "cwd": self.project().join("src").display().to_string(),
                    "stop_hook_active": false,
                },
                "waitMs": wait_ms,
            }),
        )
    }

    fn queue(&self) -> Value {
        self.call(&agent(), ops::CHECKS_QUEUE, json!({}))
    }
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !ready() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_gate_run_waits_behind_a_running_cargo_job_and_says_for_whom() {
    let r = rig("wait", CARGO);
    r.approve_and_turn_on();
    let holder = r
        .checks
        .gate
        .lane
        .acquire("/work/other-tree", "other-tree", &|| 1, &|| true)
        .unwrap();
    let reply = r.stop(300);
    assert_eq!(reply["gate"]["verdict"], "pass", "{reply}");
    assert_eq!(reply["gate"]["why"], "queued", "{reply}");
    assert_eq!(reply["gate"]["waitingFor"], "other-tree", "{reply}");
    assert_eq!(
        reply["gate"]["note"], "Checks waiting for other-tree",
        "{reply}"
    );
    let queue = r.queue();
    assert_eq!(queue["limit"], 1);
    assert_eq!(queue["running"][0]["name"], "other-tree");
    assert_eq!(queue["waiting"][0]["name"], "feature-tree");
    assert_eq!(queue["waiting"][0]["waitingFor"], "other-tree");
    assert_eq!(queue["waiting"][0]["position"], 1);
    let status = r.call(
        &agent(),
        ops::CHECKS_GATE_STATUS,
        json!({"path": r.project().display().to_string()}),
    );
    assert_eq!(
        status["projects"][0]["waitingFor"], "other-tree",
        "{status}"
    );
    assert_eq!(status["last"][0]["why"], "queued", "{status}");
    assert_eq!(status["cards"], json!([]), "{status}");
    drop(holder);
}

#[test]
fn a_queued_run_leaves_the_line_when_its_worktree_is_removed() {
    let r = rig("gone", CARGO);
    r.approve_and_turn_on();
    let holder = r
        .checks
        .gate
        .lane
        .acquire("/work/other-tree", "other-tree", &|| 1, &|| true)
        .unwrap();
    assert_eq!(r.stop(200)["gate"]["why"], "queued");
    assert_eq!(r.queue()["waiting"].as_array().map(Vec::len), Some(1));
    std::fs::remove_dir_all(r.project()).unwrap();
    wait_for("the run left the line", || {
        r.queue()["waiting"].as_array().is_some_and(Vec::is_empty)
    });
    assert_eq!(r.queue()["running"][0]["name"], "other-tree");
    drop(holder);
}

#[test]
fn a_queued_run_leaves_the_line_when_its_session_ended() {
    let r = rig("ended", CARGO);
    let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let seen = alive.clone();
    r.checks
        .link_alive(Arc::new(move |_| seen.load(Ordering::SeqCst)));
    r.approve_and_turn_on();
    let holder = r
        .checks
        .gate
        .lane
        .acquire("/work/other-tree", "other-tree", &|| 1, &|| true)
        .unwrap();
    assert_eq!(r.stop(200)["gate"]["why"], "queued");
    alive.store(false, Ordering::SeqCst);
    wait_for("the run left the line", || {
        r.queue()["waiting"].as_array().is_some_and(Vec::is_empty)
    });
    drop(holder);
}

#[test]
fn only_a_set_that_builds_with_cargo_joins_the_line() {
    let r = rig("plain", PLAIN);
    let root = r.project();
    let loaded = config::load(&root);
    let set = loaded
        .sets
        .iter()
        .find_map(|entry| entry.as_ref().ok())
        .map(|(set, _)| set)
        .unwrap();
    assert!(!r.checks.heavy_set(set, &root));
    let other = rig("heavy", CARGO);
    let root = other.project();
    let loaded = config::load(&root);
    let set = loaded
        .sets
        .iter()
        .find_map(|entry| entry.as_ref().ok())
        .map(|(set, _)| set)
        .unwrap();
    assert!(other.checks.heavy_set(set, &root));
}

#[test]
fn a_script_that_runs_cargo_counts_and_a_missing_one_does_not() {
    let r = rig("script", PLAIN);
    std::fs::write(
        r.dir.join("heavy.sh"),
        "set -e\ncargo clippy --all-targets\n",
    )
    .unwrap();
    std::fs::write(r.dir.join("light.sh"), "cargo fmt --all --check\n").unwrap();
    assert!(super::script_heavy(&r.dir, "heavy.sh"));
    assert!(!super::script_heavy(&r.dir, "light.sh"));
    assert!(!super::script_heavy(&r.dir, "missing.sh"));
    assert!(!super::script_heavy(&r.dir.join("nonexistent"), "x.sh"));
}

#[test]
fn the_queue_is_a_read_for_agents() {
    let r = rig("tier", CARGO);
    assert_eq!(r.checks.spec(ops::CHECKS_QUEUE), Some(OpSpec::AGENT_READ));
    let queue = r.queue();
    assert_eq!(queue["limit"], 1);
    assert_eq!(queue["running"], json!([]));
    assert_eq!(queue["waiting"], json!([]));
}

#[test]
fn a_queued_gate_run_blocks_the_stop_when_the_project_blocks_on_timeout() {
    let r = rig("block", CARGO);
    r.approve_and_turn_on();
    let path = r.project().display().to_string();
    r.call(
        &app(),
        ops::CHECKS_GATE_SET,
        json!({"path": path, "on": true, "onTimeout": "block"}),
    );
    let holder = r
        .checks
        .gate
        .lane
        .acquire("/work/other-tree", "other-tree", &|| 1, &|| true)
        .unwrap();
    let reply = r.stop(200);
    assert_eq!(reply["gate"]["verdict"], "block", "{reply}");
    drop(holder);
}

#[test]
fn a_run_from_the_command_line_ignores_the_last_gate_session() {
    let r = rig("cli", CARGO);
    let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let seen = alive.clone();
    r.checks
        .link_alive(Arc::new(move |_| seen.load(Ordering::SeqCst)));
    r.approve_and_turn_on();
    let holder = r
        .checks
        .gate
        .lane
        .acquire("/work/other-tree", "other-tree", &|| 1, &|| true)
        .unwrap();
    assert_eq!(r.stop(100)["gate"]["why"], "queued");
    alive.store(false, Ordering::SeqCst);
    wait_for("the gate run left the line", || {
        r.queue()["waiting"].as_array().is_some_and(Vec::is_empty)
    });
    let checks = r.checks.clone();
    let args = json!({"path": r.project().display().to_string()});
    let run = std::thread::spawn(move || checks.call(&agent(), ops::CHECKS_RUN, &args));
    wait_for("the run joined the line", || {
        r.queue()["waiting"]
            .as_array()
            .is_some_and(|w| !w.is_empty())
    });
    std::thread::sleep(Duration::from_millis(2600));
    assert_eq!(r.queue()["waiting"].as_array().map(Vec::len), Some(1));
    std::fs::remove_dir_all(r.project()).unwrap();
    assert!(run.join().unwrap().is_err());
    drop(holder);
}
