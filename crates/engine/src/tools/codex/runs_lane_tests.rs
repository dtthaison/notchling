use super::super::fake::{FakeRun, FakeSpawner};
use super::super::plan::ExitInfo;
use super::super::turn_lane::{LaneIssue, TurnAccount, TurnLanes, TurnLease};
use super::*;
use crate::delegate::quota::Detected;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::sync::Condvar;

const DONE: &str = r#"{"type":"turn.completed","usage":{}}"#;
const TURN_STARTED: &str = r#"{"type":"turn.started"}"#;
const LIMIT_LINE: &str = "You've hit your usage limit.";
const SESSION_A: &str = "019a5c3e-lane-7bbb-8ccc-000000000001";
const SESSION_B: &str = "019a5c3e-lane-7bbb-8ccc-000000000002";
const REL_A: &str =
    "2026/11/08/rollout-2026-11-08T09-00-00-019a5c3e-lane-7bbb-8ccc-000000000001.jsonl";

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Collect {
    events: Mutex<Vec<TurnEvent>>,
    changed: Condvar,
}

impl TurnSink for Collect {
    fn event(&self, event: TurnEvent) {
        self.events.lock().unwrap().push(event);
        self.changed.notify_all();
    }
}

impl Collect {
    fn wait_for(&self, n: usize) -> Vec<TurnEvent> {
        let until = Instant::now() + Duration::from_secs(10);
        let mut events = self.events.lock().unwrap();
        while events.len() < n {
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                panic!("waited for {n} events, got {:?}", *events);
            };
            let (next, _) = self.changed.wait_timeout(events, left).unwrap();
            events = next;
        }
        events.clone()
    }
}

#[derive(Clone, Default)]
struct LaneLog {
    acquired: Vec<(String, String)>,
    noted: Vec<(String, u32)>,
    ended: Vec<String>,
    limits: Vec<(String, Option<String>, String)>,
}

type LanePlan = Result<(String, PathBuf, bool), LaneIssue>;

struct FakeLanes {
    plans: Mutex<HashMap<String, LanePlan>>,
    extra_homes: Mutex<Vec<PathBuf>>,
    active_sessions: Mutex<Vec<String>>,
    log: Mutex<LaneLog>,
    ended_cv: Condvar,
    safe_to_sync: AtomicBool,
}

impl FakeLanes {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            plans: Mutex::new(HashMap::new()),
            extra_homes: Mutex::new(Vec::new()),
            active_sessions: Mutex::new(Vec::new()),
            log: Mutex::new(LaneLog::default()),
            ended_cv: Condvar::new(),
            safe_to_sync: AtomicBool::new(true),
        })
    }

    fn add_lane_home(&self, home: PathBuf) {
        let mut homes = self.extra_homes.lock().unwrap();
        if !homes.contains(&home) {
            homes.push(home);
        }
    }

    fn map_private(&self, session: &str, account: &str, home: PathBuf, shared_sessions: bool) {
        self.add_lane_home(home.clone());
        self.plans.lock().unwrap().insert(
            session.to_string(),
            Ok((account.to_string(), home, shared_sessions)),
        );
    }

    fn map_active(&self, session: &str) {
        self.active_sessions
            .lock()
            .unwrap()
            .push(session.to_string());
    }

    fn map_error(&self, session: &str, issue: LaneIssue) {
        self.plans
            .lock()
            .unwrap()
            .insert(session.to_string(), Err(issue));
    }

    fn log(&self) -> LaneLog {
        self.log.lock().unwrap().clone()
    }

    fn wait_ended(&self, count: usize) -> Vec<String> {
        let until = Instant::now() + Duration::from_secs(10);
        let mut log = self.log.lock().unwrap();
        while log.ended.len() < count {
            let Some(left) = until.checked_duration_since(Instant::now()) else {
                panic!("waited for {count} end_turn calls, got {:?}", log.ended);
            };
            let (next, _) = self.ended_cv.wait_timeout(log, left).unwrap();
            log = next;
        }
        log.ended.clone()
    }
}

struct FakeLease {
    lanes: Arc<FakeLanes>,
    account: String,
    home: PathBuf,
    shared_sessions: bool,
}

impl TurnLease for FakeLease {
    fn home(&self) -> &Path {
        &self.home
    }

    fn account_id(&self) -> &str {
        &self.account
    }

    fn shared_sessions(&self) -> bool {
        self.shared_sessions
    }

    fn note_child(&self, pid: u32) {
        self.lanes
            .log
            .lock()
            .unwrap()
            .noted
            .push((self.account.clone(), pid));
    }

    fn end(self: Box<Self>) -> bool {
        self.lanes.log.lock().unwrap().ended.push(self.account);
        self.lanes.ended_cv.notify_all();
        self.lanes.safe_to_sync.load(Ordering::SeqCst)
    }

    fn record_limit(&self, model: Option<&str>, hit: Detected) {
        self.lanes.log.lock().unwrap().limits.push((
            self.account.clone(),
            model.map(String::from),
            hit.label,
        ));
    }
}

struct LanesRef(Arc<FakeLanes>);

impl TurnLanes for LanesRef {
    fn acquire(&self, session: &str) -> Result<TurnAccount, LaneIssue> {
        if self
            .0
            .active_sessions
            .lock()
            .unwrap()
            .iter()
            .any(|s| s == session)
        {
            return Ok(TurnAccount::Active);
        }
        let Some(plan) = self.0.plans.lock().unwrap().get(session).cloned() else {
            return Ok(TurnAccount::Default);
        };
        let (account, home, shared_sessions) = plan?;
        self.0
            .log
            .lock()
            .unwrap()
            .acquired
            .push((session.to_string(), account.clone()));
        Ok(TurnAccount::Private(Box::new(FakeLease {
            lanes: self.0.clone(),
            account,
            home,
            shared_sessions,
        })))
    }

    fn lane_homes(&self) -> Vec<PathBuf> {
        self.0.extra_homes.lock().unwrap().clone()
    }

    fn conflict_message(&self) -> String {
        "history conflict".to_string()
    }
}

fn setup(
    tag: &str,
) -> (
    Dir,
    CodexRuns,
    Arc<FakeSpawner>,
    Arc<Collect>,
    Arc<FakeLanes>,
) {
    let root = std::env::temp_dir().join(format!("nl-runs-lane-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let shared = root.join("shared");
    fs::create_dir_all(shared.join("sessions/2026/11/08")).unwrap();
    fs::create_dir_all(root.join("lane-a/sessions")).unwrap();
    fs::create_dir_all(root.join("lane-b/sessions")).unwrap();
    fs::write(shared.join("sessions").join(REL_A), b"base\n").unwrap();
    let spawner = Arc::new(FakeSpawner::new());
    let sink = Arc::new(Collect::default());
    let lanes = FakeLanes::new();
    let runs = CodexRuns::new(
        spawner.clone(),
        root.join("bin").join("codex"),
        Some("usr-bin".into()),
        sink.clone(),
    );
    runs.set_codex_home(shared);
    runs.set_lanes(Arc::new(LanesRef(lanes.clone())));
    (Dir(root), runs, spawner, sink, lanes)
}

fn req(session: &str, text: &str, folder: &Path) -> Request {
    Request {
        text: text.into(),
        session: Some(session.into()),
        folder: folder.to_string_lossy().into_owned(),
        pick: Pick::default(),
        chrome: None,
        draft: None,
        start_account: None,
    }
}

fn codex_home_of(spec: &TurnSpec) -> Option<&str> {
    spec.env
        .iter()
        .find(|(k, _)| k == "CODEX_HOME")
        .and_then(|(_, v)| v.as_deref())
}

fn wait_idle(runs: &CodexRuns) {
    let until = Instant::now() + Duration::from_secs(10);
    while runs.active() > 0 && Instant::now() < until {
        std::thread::yield_now();
    }
    assert_eq!(runs.active(), 0, "runs stayed active");
}

fn with_pid(mut run: FakeRun, pid: u32) -> FakeRun {
    run.pid = Some(pid);
    run
}

#[test]
fn unrecorded_and_active_sessions_match_default_args_and_env() {
    let (dir, runs, spawner, sink, lanes) = setup("default");
    let plain_spawner = Arc::new(FakeSpawner::new());
    let plain_sink = Arc::new(Collect::default());
    let plain = CodexRuns::new(
        plain_spawner.clone(),
        dir.0.join("bin").join("codex"),
        Some("usr-bin".into()),
        plain_sink.clone(),
    );
    plain.set_codex_home(dir.0.join("shared"));

    lanes.map_active(SESSION_B);
    plain_spawner.push(FakeRun::ok(&[DONE]));
    spawner.push(FakeRun::ok(&[DONE]));
    spawner.push(FakeRun::ok(&[DONE]));

    plain.send(req(SESSION_A, "hi", &dir.0)).unwrap();
    plain_sink.wait_for(2);
    wait_idle(&plain);

    runs.send(req(SESSION_A, "hi", &dir.0)).unwrap();
    runs.send(req(SESSION_B, "hi", &dir.0)).unwrap();
    sink.wait_for(4);
    wait_idle(&runs);

    assert_eq!(spawner.specs()[0], plain_spawner.specs()[0]);
    assert_eq!(
        codex_home_of(&spawner.specs()[1]),
        codex_home_of(&plain_spawner.specs()[0])
    );
    assert!(lanes.log().acquired.is_empty());
    assert!(lanes.log().ended.is_empty());
}

#[test]
fn two_sessions_on_two_accounts_run_at_once_with_own_homes() {
    let (dir, runs, spawner, sink, lanes) = setup("two-accounts");
    let lane_a = dir.0.join("lane-a");
    let lane_b = dir.0.join("lane-b");
    lanes.map_private(SESSION_A, "acct-a", lane_a.clone(), true);
    lanes.map_private(SESSION_B, "acct-b", lane_b.clone(), true);

    spawner.push(with_pid(FakeRun::held(&[TURN_STARTED]), 111));
    spawner.push(with_pid(FakeRun::held(&[TURN_STARTED]), 222));
    runs.send(req(SESSION_A, "one", &dir.0)).unwrap();
    runs.send(req(SESSION_B, "two", &dir.0)).unwrap();

    let specs = spawner.specs();
    assert_eq!(
        codex_home_of(&specs[0]),
        Some(lane_a.to_string_lossy().as_ref())
    );
    assert_eq!(
        codex_home_of(&specs[1]),
        Some(lane_b.to_string_lossy().as_ref())
    );
    assert_eq!(
        lanes.log().noted,
        vec![("acct-a".into(), 111), ("acct-b".into(), 222)]
    );
    assert!(lanes.log().ended.is_empty());

    spawner.processes()[0].release();
    spawner.processes()[1].release();
    sink.wait_for(4);
    wait_idle(&runs);
    let mut ended = lanes.wait_ended(2);
    ended.sort();
    assert_eq!(ended, vec!["acct-a", "acct-b"]);
}

#[test]
fn stop_failed_start_thread_error_and_killed_process_all_end_turn() {
    let (dir, runs, spawner, sink, lanes) = setup("all-end");
    let lane_a = dir.0.join("lane-a");
    lanes.map_private(SESSION_A, "acct-a", lane_a, true);

    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "stop-me", &dir.0)).unwrap();
    assert!(runs.stop(SESSION_A));
    sink.wait_for(2);
    wait_idle(&runs);
    assert_eq!(lanes.wait_ended(1).len(), 1);

    spawner.push_error("boom");
    assert!(matches!(
        runs.send_if_idle(req(SESSION_A, "fail-spawn", &dir.0)),
        Err(SendError::Spawn(_))
    ));
    wait_idle(&runs);
    assert_eq!(lanes.wait_ended(2).len(), 2);

    NO_FOLLOW_THREAD.with(|no| no.set(true));
    let got = runs.send_if_idle(req(SESSION_A, "no-thread", &dir.0));
    NO_FOLLOW_THREAD.with(|no| no.set(false));
    assert!(matches!(got, Err(SendError::Spawn(_))));
    wait_idle(&runs);
    assert_eq!(lanes.wait_ended(3).len(), 3);

    let mut stubborn = FakeRun::stubborn(&[TURN_STARTED]);
    stubborn.on_interrupt = ExitInfo {
        code: None,
        signaled: true,
    };
    spawner.push(stubborn);
    runs.send(req(SESSION_A, "kill-me", &dir.0)).unwrap();
    spawner.processes()[1].kill();
    sink.wait_for(4);
    wait_idle(&runs);
    assert_eq!(lanes.wait_ended(4).len(), 4);
}

#[test]
fn close_and_wait_ends_running_turn_before_returning() {
    let (dir, runs, spawner, _sink, lanes) = setup("close");
    lanes.map_private(SESSION_A, "acct-a", dir.0.join("lane-a"), true);
    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "stay", &dir.0)).unwrap();
    runs.close_and_wait(Duration::from_secs(5));
    assert_eq!(runs.active(), 0);
    assert_eq!(lanes.log().ended, vec!["acct-a"]);
}

#[test]
fn unavailable_account_refuses_without_starting_or_falling_back() {
    let (dir, runs, spawner, sink, lanes) = setup("refuse");
    for issue in [
        LaneIssue::Busy,
        LaneIssue::SignedOut,
        LaneIssue::Removed,
        LaneIssue::Unsupported,
    ] {
        lanes.map_error(SESSION_A, issue);
        assert_eq!(
            runs.send_if_idle(req(SESSION_A, "hi", &dir.0)),
            Err(SendError::Account(issue))
        );
    }
    assert!(spawner.specs().is_empty());
    assert!(sink.events.lock().unwrap().is_empty());
    assert_eq!(runs.active(), 0);
}

#[test]
fn limit_hit_is_recorded_on_turns_own_account() {
    let (dir, runs, spawner, sink, lanes) = setup("limit");
    lanes.map_private(SESSION_A, "acct-b", dir.0.join("lane-b"), true);
    let line =
        serde_json::json!({"type": "turn.failed", "error": {"message": LIMIT_LINE}}).to_string();
    spawner.push(FakeRun::ok(&[&line]).exiting(1));
    let mut r = req(SESSION_A, "hi", &dir.0);
    r.pick.model = Some("gpt-5".into());
    runs.send(r).unwrap();
    sink.wait_for(2);
    wait_idle(&runs);
    let limits = lanes.log().limits;
    assert_eq!(limits.len(), 1, "{limits:?}");
    assert_eq!(limits[0].0, "acct-b");
    assert_eq!(limits[0].1.as_deref(), Some("gpt-5"));
}

#[test]
fn private_history_syncs_back_and_reports_conflict_without_overwrite() {
    let (dir, runs, spawner, sink, lanes) = setup("history");
    let lane_a = dir.0.join("lane-a");
    lanes.map_private(SESSION_A, "acct-a", lane_a.clone(), false);
    let shared_file = dir.0.join("shared/sessions").join(REL_A);
    let lane_file = lane_a.join("sessions").join(REL_A);

    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "grow", &dir.0)).unwrap();
    assert_eq!(fs::read(&lane_file).unwrap(), b"base\n");
    fs::write(&lane_file, b"base\nlane-grown\n").unwrap();
    spawner.processes()[0].release();
    sink.wait_for(2);
    wait_idle(&runs);
    assert_eq!(fs::read(&shared_file).unwrap(), b"base\nlane-grown\n");
    assert!(!lane_file.exists());

    spawner.push(FakeRun::held(&[TURN_STARTED]));
    runs.send(req(SESSION_A, "conflict", &dir.0)).unwrap();
    fs::write(&shared_file, b"base\nlane-grown\nshared-new\n").unwrap();
    fs::write(&lane_file, b"base\nlane-grown\nlane-new\n").unwrap();
    spawner.processes()[1].release();
    let events = sink.wait_for(4);
    wait_idle(&runs);
    assert_eq!(
        fs::read(&shared_file).unwrap(),
        b"base\nlane-grown\nshared-new\n"
    );
    assert!(!lane_file.exists());
    let prefix = format!(
        "{}-conflict-",
        lane_a.file_name().unwrap().to_string_lossy()
    );
    let moved: Vec<PathBuf> = fs::read_dir(lane_a.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix))
        })
        .collect();
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(
        fs::read(&moved[0]).unwrap(),
        b"base\nlane-grown\nlane-new\n"
    );
    assert_eq!(
        events[3],
        TurnEvent::Ended {
            session: Some(SESSION_A.into()),
            failure: Some("history conflict".into()),
        }
    );
}

#[test]
fn queued_follow_up_releases_first_lease_and_reacquires_for_second() {
    let (dir, runs, spawner, sink, lanes) = setup("requeue");
    let lane_a = dir.0.join("lane-a");
    let lane_b = dir.0.join("lane-b");
    lanes.map_private(SESSION_A, "acct-a", lane_a.clone(), true);
    spawner.push(FakeRun::held(&[TURN_STARTED]));
    spawner.push(FakeRun::ok(&[DONE]));
    runs.send(req(SESSION_A, "first", &dir.0)).unwrap();
    assert!(matches!(
        runs.send(req(SESSION_A, "second", &dir.0)),
        Ok(Sent::Queued { waiting: 1, .. })
    ));
    assert_eq!(
        runs.send_if_idle(req(SESSION_A, "overlap", &dir.0)),
        Err(SendError::Busy)
    );
    lanes.map_private(SESSION_A, "acct-b", lane_b.clone(), true);
    spawner.processes()[0].release();
    sink.wait_for(5);
    wait_idle(&runs);
    assert_eq!(
        codex_home_of(&spawner.specs()[0]),
        Some(lane_a.to_string_lossy().as_ref())
    );
    assert_eq!(
        codex_home_of(&spawner.specs()[1]),
        Some(lane_b.to_string_lossy().as_ref())
    );
    assert_eq!(lanes.wait_ended(2), vec!["acct-a", "acct-b"]);
}

#[path = "runs_lane_round2_tests.rs"]
mod round2;

#[path = "runs_lane_round3_tests.rs"]
mod round3;

#[path = "runs_lane_starts_tests.rs"]
mod starts;
