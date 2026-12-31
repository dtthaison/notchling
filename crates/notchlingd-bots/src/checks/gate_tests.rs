use crate::checks_gate::{project_of, GateLink};
use crate::checks_ops::ChecksOps;
use crate::op_group::OpGroup;
use notchling_local_api::{ops, Caller, ClientKind, ErrorCode, OpSpec, Tier};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn caller(tier: Tier, client: ClientKind) -> Caller {
    Caller {
        tier,
        client,
        peer: None,
        pid: Some(4242),
    }
}

fn hook() -> Caller {
    caller(Tier::Agent, ClientKind::Hook)
}

fn app() -> Caller {
    caller(Tier::App, ClientKind::App)
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nl-checks-gate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("project").join(".notchling")).ok();
    std::fs::create_dir_all(dir.join("project").join("src")).ok();
    std::fs::create_dir_all(dir.join("data")).ok();
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

const FAILING: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"no","run":["/bin/ls","nothing-here"]}]}},"env":{"pass":["PATH"]}}"#;

struct Rig {
    pub dir: PathBuf,
    checks: Arc<ChecksOps>,
    acting: Arc<AtomicBool>,
    peer: Arc<AtomicBool>,
}

fn rig(name: &str, file: &str) -> Rig {
    let dir = temp(name);
    std::fs::write(
        dir.join("project").join(".notchling").join("checks.json"),
        file,
    )
    .ok();
    let checks = ChecksOps::with_data(Arc::new(|| 7), Some(&dir.join("data")), None);
    let acting = Arc::new(AtomicBool::new(true));
    let peer = Arc::new(AtomicBool::new(true));
    let (a, p) = (acting.clone(), peer.clone());
    checks.link_gate(GateLink {
        acting: Arc::new(move || a.load(Ordering::SeqCst)),
        peer: Arc::new(move |_, _| p.load(Ordering::SeqCst)),
    });
    Rig {
        dir,
        checks,
        acting,
        peer,
    }
}

impl Rig {
    fn project(&self) -> String {
        self.dir.join("project").display().to_string()
    }

    fn event(&self, active: bool) -> Value {
        json!({
            "hook_event_name": "Stop",
            "session_id": "s1",
            "cwd": self.dir.join("project").join("src").display().to_string(),
            "stop_hook_active": active,
        })
    }

    fn stop(&self, active: bool) -> Value {
        self.checks
            .call(
                &hook(),
                ops::CHECKS_GATE_REQUEST,
                &json!({"event": self.event(active), "waitMs": 30_000}),
            )
            .unwrap()
    }

    fn turn_on(&self) {
        self.checks
            .call(
                &app(),
                ops::CHECKS_GATE_SET,
                &json!({"path": self.project(), "on": true}),
            )
            .unwrap();
    }
}

fn why(reply: &Value) -> &str {
    assert_eq!(reply["gate"]["verdict"], "pass", "{reply}");
    reply["gate"]["why"].as_str().unwrap_or_default()
}

#[test]
fn tiers_keep_the_switch_with_the_user() {
    let r = rig("tiers", FAILING);
    assert_eq!(
        r.checks.spec(ops::CHECKS_GATE_STATUS),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        r.checks.spec(ops::CHECKS_GATE_REQUEST),
        Some(OpSpec::AGENT_HOOK)
    );
    assert_eq!(r.checks.spec(ops::CHECKS_GATE_SET), Some(OpSpec::APP));
    assert_eq!(r.checks.spec(ops::CHECKS_GATE_PAUSE), Some(OpSpec::APP));
}

#[test]
fn the_gate_is_off_until_the_user_turns_it_on() {
    let r = rig("off", FAILING);
    assert_eq!(why(&r.stop(false)), "off");
    let status = r
        .checks
        .call(
            &caller(Tier::Agent, ClientKind::Cli),
            ops::CHECKS_GATE_STATUS,
            &json!({"path": r.project()}),
        )
        .unwrap();
    assert_eq!(status["projects"][0]["on"], false);
    assert_eq!(status["projects"][0]["maxRetries"], 3);
}

#[test]
fn status_lists_a_mode_for_each_tool() {
    let r = rig("modes", FAILING);
    let status = r
        .checks
        .call(
            &caller(Tier::Agent, ClientKind::Cli),
            ops::CHECKS_GATE_STATUS,
            &json!({"path": r.project()}),
        )
        .unwrap();
    for (tool, mode) in [
        ("claude", "blocking"),
        ("notchling", "blocking"),
        ("codex", "after_turn"),
        ("antigravity", "after_turn"),
    ] {
        assert_eq!(status["tools"][tool], mode, "{tool}");
    }
    assert_eq!(status["projects"][0]["tools"]["codex"], "none");
    assert_eq!(status["projects"][0]["tools"]["notchling"], "blocking");
}

#[test]
fn only_the_hook_may_ask() {
    let r = rig("client", FAILING);
    let err = r
        .checks
        .call(
            &caller(Tier::Agent, ClientKind::Cli),
            ops::CHECKS_GATE_REQUEST,
            &json!({"event": r.event(false)}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
}

#[test]
fn a_hook_from_another_session_is_refused() {
    let r = rig("peer", FAILING);
    r.turn_on();
    r.peer.store(false, Ordering::SeqCst);
    let err = r
        .checks
        .call(
            &hook(),
            ops::CHECKS_GATE_REQUEST,
            &json!({"event": r.event(false)}),
        )
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Forbidden);
}

#[test]
fn passes_with_acting_off_or_another_event() {
    let r = rig("acting", FAILING);
    r.turn_on();
    r.acting.store(false, Ordering::SeqCst);
    assert_eq!(why(&r.stop(false)), "off");
    r.acting.store(true, Ordering::SeqCst);
    let mut event = r.event(false);
    event["hook_event_name"] = json!("SubagentStop");
    let reply = r
        .checks
        .call(&hook(), ops::CHECKS_GATE_REQUEST, &json!({"event": event}))
        .unwrap();
    assert_eq!(why(&reply), "off");
}

#[test]
fn passes_without_a_checks_file_or_an_approved_set() {
    let r = rig("noapprove", FAILING);
    r.turn_on();
    assert_eq!(why(&r.stop(false)), "not_approved");
    let mut event = r.event(false);
    event["cwd"] = json!(r.dir.join("data").display().to_string());
    let reply = r
        .checks
        .call(&hook(), ops::CHECKS_GATE_REQUEST, &json!({"event": event}))
        .unwrap();
    assert_eq!(why(&reply), "no_config");
}

fn beside_a_reserved_name() -> String {
    let mut file: Value = serde_json::from_str(FAILING).unwrap();
    file["sets"]["repro"] = file["sets"]["fast"].clone();
    file.to_string()
}

#[test]
fn a_set_with_a_reserved_name_never_hides_the_set_the_gate_runs() {
    let r = rig("reserved", &beside_a_reserved_name());
    r.turn_on();
    assert_eq!(why(&r.stop(false)), "not_approved");
}

#[cfg(target_os = "macos")]
#[test]
fn the_gate_still_blocks_beside_a_set_with_a_reserved_name() {
    let r = rig("reserved-block", &beside_a_reserved_name());
    r.turn_on();
    approve(&r);
    let reply = r.stop(false);
    assert_eq!(reply["gate"]["verdict"], "block", "{reply}");
}

#[test]
fn set_checks_its_values_and_agents_never_reach_it() {
    let r = rig("set", FAILING);
    r.checks
        .link_claude_settings(r.dir.join("claude").join("settings.json"));
    let bad = r
        .checks
        .call(
            &app(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.project(), "maxRetries": 9}),
        )
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::BadRequest);
    let done = r
        .checks
        .call(
            &app(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.project(), "on": true, "maxRetries": 2, "onTimeout": "block"}),
        )
        .unwrap();
    assert_eq!(done["project"]["on"], true);
    assert_eq!(done["project"]["maxRetries"], 2);
    assert_eq!(done["project"]["onTimeout"], "block");
    assert_eq!(done["slot"], false);
}

#[test]
fn a_paused_session_passes() {
    let r = rig("pause", FAILING);
    r.turn_on();
    r.checks
        .call(
            &app(),
            ops::CHECKS_GATE_PAUSE,
            &json!({"session": "s1", "paused": true}),
        )
        .unwrap();
    assert_eq!(why(&r.stop(false)), "paused");
}

#[test]
fn the_card_names_the_project_and_pauses_the_session() {
    use crate::inbox_ops::Responder;
    use notchling_engine::inbox::ActionId;
    use notchling_work::checks::gate::{GateBook, PassReason};
    let item = super::card_item("checks-gate:s1:7", "s1", "/work/app", "Checks failed: x", 7);
    assert!(item.title.contains("app"), "{}", item.title);
    assert_eq!(item.detail, "Checks failed: x");
    assert_eq!(item.source.session.as_deref(), Some("s1"));
    assert_eq!(item.actions[0].id, ActionId::Stop);
    let book = Arc::new(std::sync::Mutex::new(GateBook::default()));
    let pause = super::PauseSession {
        book: book.clone(),
        session: "s1".to_string(),
    };
    assert!(pause.answered(&item, ActionId::Stop));
    let paused = book
        .lock()
        .map(|mut b| b.begin("s1", false, 3))
        .unwrap_or(None);
    assert_eq!(paused, Some(PassReason::Paused));
}

#[test]
fn the_project_is_the_nearest_folder_with_a_checks_file() {
    let r = rig("nearest", FAILING);
    let found = project_of(&r.dir.join("project").join("src"));
    assert_eq!(found.as_deref(), Some(r.dir.join("project").as_path()));
    assert_eq!(project_of(Path::new("/")), None);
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
#[test]
fn a_failing_set_blocks_then_gives_up_with_one_card() {
    let r = rig("fail", FAILING);
    r.turn_on();
    approve(&r);
    let first = r.stop(false);
    assert_eq!(first["gate"]["verdict"], "block", "{first}");
    let reason = first["gate"]["reason"].as_str().unwrap_or_default();
    assert!(
        reason.starts_with("Checks failed: no failed (exit "),
        "{reason}"
    );
    assert!(reason.contains("nothing-here"), "{reason}");
    assert_eq!(r.stop(true)["gate"]["verdict"], "block");
    let third = r.stop(true);
    assert_eq!(why(&third), "gave_up");
    assert_eq!(third["gate"]["card"], true);
    assert_eq!(why(&r.stop(true)), "retries_spent");
    let status = r
        .checks
        .call(
            &caller(Tier::Agent, ClientKind::Cli),
            ops::CHECKS_GATE_STATUS,
            &json!({"session": "s1"}),
        )
        .unwrap();
    let cards = status["cards"].as_array().cloned().unwrap_or_default();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["kind"], "checks_gate");
    assert!(cards[0]["id"]
        .as_str()
        .unwrap_or_default()
        .starts_with("checks-gate:s1:"));
    assert_eq!(status["chain"]["attempts"], 3);
}

#[cfg(target_os = "macos")]
const PASSING: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"ok","run":["/bin/echo","hi"]}]}},"env":{"pass":["PATH"]}}"#;

#[cfg(target_os = "macos")]
const SLOW_FAILING: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"wait","run":["/bin/sleep","1"]},{"id":"no","run":["/bin/ls","nothing-here"]}]}},"env":{"pass":["PATH"]}}"#;

#[cfg(target_os = "macos")]
impl Rig {
    fn stop_within(&self, active: bool, wait_ms: u64) -> Value {
        self.checks
            .call(
                &hook(),
                ops::CHECKS_GATE_REQUEST,
                &json!({"event": self.event(active), "waitMs": wait_ms}),
            )
            .unwrap()
    }

    fn fake_tree(&self) -> Arc<std::sync::Mutex<String>> {
        let tree = Arc::new(std::sync::Mutex::new("a".to_string()));
        let seen = tree.clone();
        self.checks.link_tree(Arc::new(move |_| {
            Some(crate::checks_gate_run::TreeState::fake(
                seen.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            ))
        }));
        tree
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_turn_that_changed_no_file_passes_without_running() {
    let r = rig("unchanged", PASSING);
    let tree = r.fake_tree();
    r.turn_on();
    approve(&r);
    assert_eq!(why(&r.stop(false)), "green");
    assert_eq!(why(&r.stop(false)), "unchanged");
    *tree.lock().unwrap_or_else(|e| e.into_inner()) = "b".to_string();
    assert_eq!(why(&r.stop(false)), "green");
}

#[cfg(target_os = "macos")]
#[test]
fn the_phone_board_gets_the_last_answer_of_each_session() {
    let r = rig("board", FAILING);
    let board = crate::checks_gate_run::GateBoard::default();
    r.checks.link_board(board.clone());
    r.turn_on();
    approve(&r);
    r.stop(false);
    let rows = board.lock().unwrap_or_else(|e| e.into_inner());
    let gate = rows.get("s1").cloned().unwrap();
    assert_eq!(gate.verdict, "block");
    assert_eq!(gate.attempts, 1);
    assert!(gate
        .reason
        .unwrap_or_default()
        .starts_with("Checks failed:"));
}

#[cfg(target_os = "macos")]
#[derive(Default)]
struct Feed(std::sync::Mutex<Vec<(String, String, Value)>>);

#[cfg(target_os = "macos")]
impl crate::acting_ops::Room for Feed {
    fn publish(&self, topic: &str, event: &str, data: &Value) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push((
            topic.to_string(),
            event.to_string(),
            data.clone(),
        ));
    }
    fn can_answer(&self) -> bool {
        true
    }
    fn can_follow(&self, _: &str) -> bool {
        true
    }
}

#[cfg(target_os = "macos")]
#[test]
fn every_answer_goes_on_the_session_stream() {
    let r = rig("feed", FAILING);
    let feed = Arc::new(Feed::default());
    r.checks.link_room(feed.clone());
    r.turn_on();
    approve(&r);
    r.stop(false);
    let rows = feed.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(rows.len(), 1);
    let (topic, event, data) = &rows[0];
    assert_eq!(topic, notchling_local_api::topics::SESSIONS);
    assert_eq!(event, notchling_local_api::topics::CHECKS_GATE);
    assert_eq!(data["session"], "s1");
    assert_eq!(data["verdict"], "block");
    assert_eq!(data["attempt"], 1);
}

#[cfg(target_os = "macos")]
#[test]
fn turning_the_gate_off_clears_a_failure_on_the_next_stop() {
    let r = rig("feed-clear", FAILING);
    let feed = Arc::new(Feed::default());
    r.checks.link_room(feed.clone());
    let board = crate::checks_gate_run::GateBoard::default();
    r.checks.link_board(board.clone());
    r.turn_on();
    approve(&r);
    r.stop(false);
    r.checks
        .call(
            &app(),
            ops::CHECKS_GATE_SET,
            &json!({"path": r.project(), "on": false}),
        )
        .unwrap();
    assert_eq!(why(&r.stop(false)), "off");
    let rows = feed.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].2["verdict"], "pass");
    assert_eq!(rows[1].2["why"], "off");
    let gate = board
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get("s1")
        .cloned()
        .unwrap();
    assert_eq!(gate.verdict, "pass");
    assert_eq!(why(&r.stop(false)), "off");
    assert_eq!(feed.0.lock().unwrap_or_else(|e| e.into_inner()).len(), 2);
}

#[cfg(target_os = "macos")]
#[test]
fn a_pass_goes_on_the_session_stream_and_a_gate_off_stays_quiet() {
    let r = rig("feed-pass", PASSING);
    let feed = Arc::new(Feed::default());
    r.checks.link_room(feed.clone());
    r.stop(false);
    assert!(feed.0.lock().unwrap_or_else(|e| e.into_inner()).is_empty());
    r.turn_on();
    approve(&r);
    r.stop(false);
    let rows = feed.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].2["verdict"], "pass");
    assert_eq!(rows[0].2["why"], "green");
}

#[cfg(target_os = "macos")]
#[test]
fn a_failure_is_never_passed_as_unchanged() {
    let r = rig("unchanged-fail", FAILING);
    let _tree = r.fake_tree();
    r.turn_on();
    approve(&r);
    assert_eq!(r.stop(false)["gate"]["verdict"], "block");
    assert_eq!(r.stop(true)["gate"]["verdict"], "block");
}

#[cfg(target_os = "macos")]
#[test]
fn a_run_past_the_wait_keeps_going_and_the_next_stop_reuses_it() {
    let r = rig("carry", SLOW_FAILING);
    let _tree = r.fake_tree();
    r.turn_on();
    approve(&r);
    assert_eq!(why(&r.stop_within(false, 100)), "timeout");
    let next = r.stop_within(false, 30_000);
    assert_eq!(next["gate"]["verdict"], "block", "{next}");
    assert!(next["gate"]["reason"]
        .as_str()
        .unwrap_or_default()
        .contains("nothing-here"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_finished_run_for_an_older_tree_is_dropped() {
    let r = rig("stale", SLOW_FAILING);
    let tree = r.fake_tree();
    r.turn_on();
    approve(&r);
    assert_eq!(why(&r.stop_within(false, 100)), "timeout");
    std::thread::sleep(std::time::Duration::from_millis(1500));
    *tree.lock().unwrap_or_else(|e| e.into_inner()) = "b".to_string();
    std::fs::write(
        r.dir.join("project").join(".notchling").join("checks.json"),
        PASSING,
    )
    .ok();
    approve(&r);
    assert_eq!(why(&r.stop_within(false, 30_000)), "green");
}

#[cfg(target_os = "macos")]
#[test]
fn three_timeouts_in_a_row_raise_one_slow_card() {
    let r = rig("slow", SLOW_FAILING);
    r.turn_on();
    approve(&r);
    let cards = |r: &Rig| {
        r.checks
            .call(
                &caller(Tier::Agent, ClientKind::Cli),
                ops::CHECKS_GATE_STATUS,
                &json!({}),
            )
            .unwrap()["cards"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    assert_eq!(why(&r.stop_within(false, 50)), "timeout");
    assert_eq!(why(&r.stop_within(false, 50)), "timeout");
    assert!(cards(&r).is_empty());
    assert_eq!(why(&r.stop_within(false, 50)), "timeout");
    let raised = cards(&r);
    assert_eq!(raised.len(), 1, "{raised:?}");
    assert_eq!(raised[0]["kind"], "checks_gate_slow");
}

#[cfg(target_os = "macos")]
const STEP_TIMES_OUT: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"guard-lint","run":["/bin/sleep","5"],"timeoutSeconds":1}]}},"env":{"pass":["PATH"]}}"#;

#[cfg(target_os = "macos")]
#[test]
fn a_step_that_times_out_on_a_busy_machine_is_skipped_not_blocked() {
    let r = rig("busy-skip", STEP_TIMES_OUT);
    r.checks.link_busy(Arc::new(|| true));
    r.turn_on();
    approve(&r);
    let reply = r.stop(false);
    assert_eq!(why(&reply), "machine_busy");
    assert_eq!(reply["gate"]["note"], "Checks skipped: machine busy");
    let status = r
        .checks
        .call(
            &caller(Tier::Agent, ClientKind::Cli),
            ops::CHECKS_GATE_STATUS,
            &json!({"session": "s1"}),
        )
        .unwrap();
    assert_eq!(status["chain"]["attempts"], 0, "{status}");
}

#[cfg(target_os = "macos")]
#[test]
fn busy_timeouts_still_count_toward_the_slow_card() {
    let r = rig("busy-slow", STEP_TIMES_OUT);
    r.checks.link_busy(Arc::new(|| true));
    r.turn_on();
    approve(&r);
    let slow = |r: &Rig| {
        r.checks
            .call(
                &caller(Tier::Agent, ClientKind::Cli),
                ops::CHECKS_GATE_STATUS,
                &json!({}),
            )
            .unwrap()["cards"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|c| c["kind"] == "checks_gate_slow")
            .count()
    };
    assert_eq!(why(&r.stop(false)), "machine_busy");
    assert_eq!(why(&r.stop(false)), "machine_busy");
    assert_eq!(slow(&r), 0);
    r.stop(false);
    assert_eq!(slow(&r), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn load_sampled_after_the_run_does_not_excuse_a_timeout() {
    let r = rig("busy-after", STEP_TIMES_OUT);
    r.checks.link_busy(Arc::new(|| {
        std::thread::current().name() != Some("checks-gate")
    }));
    r.turn_on();
    approve(&r);
    let reply = r.stop(false);
    assert_eq!(reply["gate"]["verdict"], "block", "{reply}");
}

#[cfg(target_os = "macos")]
#[test]
fn a_step_that_times_out_on_an_idle_machine_still_blocks() {
    let r = rig("busy-idle", STEP_TIMES_OUT);
    r.checks.link_busy(Arc::new(|| false));
    r.turn_on();
    approve(&r);
    let reply = r.stop(false);
    assert_eq!(reply["gate"]["verdict"], "block", "{reply}");
    let reason = reply["gate"]["reason"].as_str().unwrap_or_default();
    assert!(reason.contains("guard-lint timed out"), "{reason}");
}

#[cfg(target_os = "macos")]
const PATH_PROGRAM_MISSING: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"fmt","run":["./nl-no-such-script-567.sh"]}]}},"env":{"pass":["PATH"]}}"#;

#[cfg(target_os = "macos")]
#[test]
fn a_program_given_by_path_that_is_missing_blocks() {
    let r = rig("missing-path-program", PATH_PROGRAM_MISSING);
    r.turn_on();
    approve(&r);
    let reply = r.stop(false);
    assert_eq!(reply["gate"]["verdict"], "block", "{reply}");
}

#[cfg(target_os = "macos")]
const PROGRAM_MISSING: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"fmt","run":["nl-no-such-tool-567","--check"]}]}},"env":{"pass":["PATH"]}}"#;

#[cfg(target_os = "macos")]
#[test]
fn a_program_missing_under_the_sandbox_is_not_run_and_does_not_block() {
    let r = rig("missing-program", PROGRAM_MISSING);
    r.turn_on();
    approve(&r);
    let reply = r.stop(false);
    assert_eq!(why(&reply), "could_not_run", "{reply}");
    let note = reply["gate"]["note"].as_str().unwrap_or_default();
    assert!(note.contains("fmt"), "{note}");
    assert!(note.contains("nl-no-such-tool-567"), "{note}");
}

#[test]
fn the_machine_is_busy_when_load_reaches_one_and_a_half_times_the_cores() {
    use crate::checks_gate_run::busy_at;
    assert!(busy_at(12.5, 8));
    assert!(busy_at(12.0, 8));
    assert!(!busy_at(11.9, 8));
    assert!(!busy_at(8.0, 8));
    assert!(busy_at(1.5, 0));
    assert!(!busy_at(1.0, 0));
}

#[test]
fn the_slow_card_names_the_project_and_only_dismisses() {
    let item = crate::checks_gate_run::slow_item("checks-gate-slow:/p/app:1", "/p/app", 60, 1);
    assert!(item.title.contains("app"), "{}", item.title);
    assert!(item.detail.contains("60"), "{}", item.detail);
    assert_eq!(item.actions.len(), 1);
}
