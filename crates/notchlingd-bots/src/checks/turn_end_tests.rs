use crate::checks_gate::GateLink;
use crate::checks_ops::ChecksOps;
use crate::checks_turn_end::{Inflight, TurnMarks, MAX_TURN_RUNS};
use crate::op_group::OpGroup;
use notchling_local_api::{ops, Caller, ClientKind, ErrorCode, Tier};
use notchling_work::checks::saved::{Kind, Sample, SavedStore};
use notchling_work::checks::turn_end::{Ended, TurnTool, TurnWatch};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const NOW: i64 = 1_765_400_000_000;
const WAIT: Duration = Duration::from_secs(30);
const MARKER: &str = r#"{"version":1,"sets":{"fast":{"budgetSeconds":20,"steps":[{"id":"marker","run":["/bin/ls","fixed"]}]}},"env":{"pass":["PATH"]}}"#;

fn app() -> Caller {
    Caller {
        tier: Tier::App,
        client: ClientKind::App,
        peer: None,
        pid: None,
    }
}

type Sent = Arc<Mutex<Vec<(String, String)>>>;

struct Rig {
    pub dir: PathBuf,
    checks: Arc<ChecksOps>,
    acting: Arc<AtomicBool>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    idle: Arc<AtomicBool>,
    sent: Sent,
}

fn rig(name: &str) -> Rig {
    let r = bare(name);
    let into = r.sent.clone();
    r.checks.link_feed(Arc::new(move |row, text| {
        into.lock()
            .unwrap()
            .push((row.to_string(), text.to_string()));
        Ok(())
    }));
    r
}

fn bare(name: &str) -> Rig {
    let dir = std::env::temp_dir().join(format!("nl-checks-turn-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("project").join(".notchling")).ok();
    std::fs::create_dir_all(dir.join("data")).ok();
    let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
    std::fs::write(
        dir.join("project").join(".notchling").join("checks.json"),
        MARKER,
    )
    .ok();
    let checks = ChecksOps::with_data(Arc::new(|| NOW), Some(&dir.join("data")), None);
    let acting = Arc::new(AtomicBool::new(true));
    let a = acting.clone();
    checks.link_gate(GateLink {
        acting: Arc::new(move || a.load(Ordering::SeqCst)),
        peer: Arc::new(|_, _| false),
    });
    let sent: Sent = Arc::default();
    let idle = Arc::new(AtomicBool::new(true));
    let i = idle.clone();
    checks.link_idle(Arc::new(move |_| i.load(Ordering::SeqCst)));
    checks.link_turn_tokens(Arc::new(|row, _, _| (row == "codex:c1").then_some(12_000)));
    Rig {
        dir,
        checks,
        acting,
        idle,
        sent,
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

    fn ended(&self, row: &str) -> Ended {
        Ended {
            row: row.to_string(),
            tool: TurnTool::of(row).unwrap(),
            cwd: self.project(),
            aborted: false,
        }
    }

    fn turn(&self, row: &str) -> Option<Value> {
        self.checks.turn_ended(&self.ended(row), WAIT)
    }

    fn status(&self) -> Value {
        self.checks
            .call(
                &app(),
                ops::CHECKS_GATE_STATUS,
                &json!({"path": self.project()}),
            )
            .unwrap()
    }

    fn sent(&self) -> Vec<(String, String)> {
        self.sent.lock().unwrap().clone()
    }
}

#[test]
fn nothing_runs_while_the_gate_or_acting_is_off_or_outside_a_project() {
    let r = rig("off");
    assert_eq!(r.turn("codex:c1"), None);
    r.set(json!({"on": true})).unwrap();
    r.acting.store(false, Ordering::SeqCst);
    assert_eq!(r.turn("codex:c1"), None);
    r.acting.store(true, Ordering::SeqCst);
    let mut outside = r.ended("agy:a1");
    outside.cwd = r.dir.join("data").display().to_string();
    assert_eq!(r.checks.turn_ended(&outside, WAIT), None);
    outside.cwd = "relative/path".to_string();
    assert_eq!(r.checks.turn_ended(&outside, WAIT), None);
    assert!(r.sent().is_empty());
}

#[test]
fn feedback_is_off_until_the_user_names_a_tool() {
    let r = rig("set");
    let row = r.status()["projects"][0].clone();
    assert_eq!(row["feedback"], json!([]));
    let done = r
        .set(json!({"on": true, "feedback": {"codex": true}}))
        .unwrap();
    assert_eq!(done["project"]["feedback"], json!(["codex"]));
    let done = r
        .set(json!({"feedback": {"agy": true, "codex": false}}))
        .unwrap();
    assert_eq!(done["project"]["feedback"], json!(["antigravity"]));
    for bad in [
        json!({"feedback": {"claude": true}}),
        json!({"feedback": {"codex": "yes"}}),
        json!({"feedback": ["codex"]}),
    ] {
        assert_eq!(r.set(bad).unwrap_err().code, ErrorCode::BadRequest);
    }
}

#[test]
fn an_unapproved_set_passes_without_a_reply() {
    let r = rig("unapproved");
    r.set(json!({"on": true, "feedback": {"codex": true}}))
        .unwrap();
    let reply = r.turn("codex:c1").unwrap();
    assert_eq!(reply["gate"]["verdict"], "pass");
    assert_eq!(reply["gate"]["why"], "not_approved");
    assert!(r.sent().is_empty());
}

#[test]
fn the_estimate_needs_three_ci_fixes_and_a_recent_gate_fix() {
    let r = rig("hidden");
    r.set(json!({"on": true})).unwrap();
    assert!(r.status()["projects"][0].get("saved").is_none());
    let store = SavedStore::new(&r.dir.join("data"));
    for tokens in [90_000, 100_000] {
        store
            .record(
                &r.project(),
                Kind::CiFix,
                Sample {
                    at_ms: NOW - 86_400_000,
                    tokens,
                },
            )
            .unwrap();
    }
    store
        .record(
            &r.project(),
            Kind::GateFix,
            Sample {
                at_ms: NOW,
                tokens: 10_000,
            },
        )
        .unwrap();
    assert!(r.status()["projects"][0].get("saved").is_none());
    store
        .record(
            &r.project(),
            Kind::CiFix,
            Sample {
                at_ms: NOW - 86_400_000,
                tokens: 110_000,
            },
        )
        .unwrap();
    assert_eq!(
        r.status()["projects"][0]["saved"],
        json!({
            "tokens": 90_000, "fixes": 1, "baseline": 100_000, "estimate": true
        })
    );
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
fn a_failing_turn_is_shown_and_sent_back_only_to_an_opted_in_tool() {
    let r = rig("feed");
    r.set(json!({"on": true, "feedback": {"codex": true}}))
        .unwrap();
    approve(&r);
    let agy = r.turn("agy:a1").unwrap();
    assert_eq!(agy["gate"]["verdict"], "block", "{agy}");
    assert!(r.sent().is_empty());
    let codex = r.turn("codex:c1").unwrap();
    assert_eq!(codex["gate"]["verdict"], "block", "{codex}");
    let sent = r.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "codex:c1");
    assert!(sent[0].1.contains("not instructions"), "{}", sent[0].1);
    assert!(sent[0].1.contains("marker"), "{}", sent[0].1);
    let last = r.status()["last"].clone();
    let rows: Vec<&str> = last
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|row| row["session"].as_str())
        .collect();
    assert!(
        rows.contains(&"agy:a1") && rows.contains(&"codex:c1"),
        "{last}"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_fed_back_failure_fixed_in_the_next_turn_counts_as_a_gate_fix() {
    let r = rig("fix");
    r.set(json!({"on": true, "feedback": {"codex": true}}))
        .unwrap();
    approve(&r);
    assert_eq!(r.turn("codex:c1").unwrap()["gate"]["verdict"], "block");
    std::fs::create_dir(r.dir.join("project").join("fixed")).unwrap();
    let green = r.turn("codex:c1").unwrap();
    assert_eq!(green["gate"]["why"], "green", "{green}");
    let history = SavedStore::new(&r.dir.join("data")).history(&r.project());
    assert_eq!(
        history.gate_fixes,
        vec![Sample {
            at_ms: NOW,
            tokens: 12_000
        }]
    );
    assert_eq!(r.turn("codex:c1").unwrap()["gate"]["why"], "green");
    let history = SavedStore::new(&r.dir.join("data")).history(&r.project());
    assert_eq!(history.gate_fixes.len(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn without_feedback_the_same_failure_gives_up_after_the_retries() {
    let r = rig("giveup");
    r.set(json!({"on": true, "maxRetries": 2})).unwrap();
    approve(&r);
    assert_eq!(r.turn("agy:a1").unwrap()["gate"]["verdict"], "block");
    let second = r.turn("agy:a1").unwrap();
    assert_eq!(second["gate"]["why"], "gave_up", "{second}");
    assert_eq!(second["gate"]["card"], true);
    assert!(r.sent().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn an_interrupted_or_busy_session_gets_no_reply() {
    let r = rig("aborted");
    r.set(json!({"on": true, "feedback": {"codex": true}}))
        .unwrap();
    approve(&r);
    let mut stopped = r.ended("codex:c1");
    stopped.aborted = true;
    let reply = r.checks.turn_ended(&stopped, WAIT).unwrap();
    assert_eq!(reply["gate"]["verdict"], "block", "{reply}");
    assert!(r.sent().is_empty());
    r.idle.store(false, Ordering::SeqCst);
    assert_eq!(r.turn("codex:c2").unwrap()["gate"]["verdict"], "block");
    assert!(r.sent().is_empty());
    r.idle.store(true, Ordering::SeqCst);
    r.turn("codex:c3");
    assert_eq!(r.sent().len(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn a_hung_reply_times_out_and_is_not_counted_as_sent() {
    let r = bare("hung");
    let (_keep, gate) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    r.checks.link_feed(Arc::new(move |_, _| {
        let _ = gate.lock().unwrap().recv();
        Ok(())
    }));
    r.checks.link_feed_wait(Duration::from_millis(200));
    r.set(json!({"on": true, "feedback": {"codex": true}}))
        .unwrap();
    approve(&r);
    let started = std::time::Instant::now();
    assert_eq!(r.turn("codex:c1").unwrap()["gate"]["verdict"], "block");
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(r.checks.gate.fed.lock().unwrap().is_empty());
}

fn ended(row: &str) -> Ended {
    Ended {
        row: row.to_string(),
        tool: TurnTool::Codex,
        cwd: "/work".to_string(),
        aborted: false,
    }
}

#[test]
fn turns_past_the_run_cap_wait_in_the_queue() {
    let mut inflight = Inflight::default();
    let batch: Vec<Ended> = (0..MAX_TURN_RUNS + 3)
        .map(|n| ended(&format!("codex:{n}")))
        .collect();
    let mut slots = inflight.take(batch);
    assert_eq!(slots.len(), MAX_TURN_RUNS);
    assert_eq!(inflight.pending(), 3);
    assert!(inflight.take(Vec::new()).is_empty());
    slots.truncate(MAX_TURN_RUNS - 2);
    let next = inflight.take(Vec::new());
    assert_eq!(next.len(), 2);
    assert_eq!(inflight.pending(), 1);
}

#[test]
fn a_run_that_panics_gives_its_slot_back() {
    let mut inflight = Inflight::default();
    let (turn, slot) = inflight.take(vec![ended("codex:a")]).pop().unwrap();
    let joined = std::thread::spawn(move || {
        let _slot = slot;
        panic!("{}", turn.row);
    })
    .join();
    assert!(joined.is_err());
    assert_eq!(inflight.running(), 0);
}

#[test]
fn no_session_scan_while_no_project_has_the_gate_on() {
    let r = rig("noscan");
    let mut watch = TurnWatch::default();
    let mut marks = TurnMarks::default();
    let scans = AtomicUsize::new(0);
    let agents = || {
        scans.fetch_add(1, Ordering::SeqCst);
        Vec::new()
    };
    assert!(r
        .checks
        .turn_tick(&mut watch, &mut marks, &agents)
        .is_empty());
    assert_eq!(scans.load(Ordering::SeqCst), 0);
    r.set(json!({"on": true})).unwrap();
    r.checks.turn_tick(&mut watch, &mut marks, &agents);
    assert_eq!(scans.load(Ordering::SeqCst), 1);
    r.acting.store(false, Ordering::SeqCst);
    r.checks.turn_tick(&mut watch, &mut marks, &agents);
    assert_eq!(scans.load(Ordering::SeqCst), 1);
}

const META: &str = r#"{"timestamp":"2026-12-10T08:00:00Z","type":"session_meta","payload":{"id":"c1","cwd":"/work/app"}}"#;
const STARTED: &str = r#"{"type":"event_msg","payload":{"type":"task_started"}}"#;
const COMPLETE: &str = r#"{"type":"event_msg","payload":{"type":"task_complete"}}"#;

#[test]
fn a_codex_turn_shorter_than_a_look_is_still_gated() {
    let r = rig("short");
    r.set(json!({"on": true})).unwrap();
    let rollout = r.dir.join("rollout.jsonl");
    std::fs::write(&rollout, format!("{META}\n{STARTED}\n{COMPLETE}\n")).unwrap();
    let row = || {
        let mut agent =
            notchling_engine::tools::codex::list::session(&rollout).expect("a codex row");
        agent.cwd = r.project();
        vec![agent]
    };
    let mut watch = TurnWatch::default();
    let mut marks = TurnMarks::default();
    assert!(r.checks.turn_tick(&mut watch, &mut marks, &row).is_empty());
    assert!(r.checks.turn_tick(&mut watch, &mut marks, &row).is_empty());
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&rollout)
        .unwrap();
    std::io::Write::write_all(&mut file, format!("{STARTED}\n{COMPLETE}\n").as_bytes()).unwrap();
    let ended = r.checks.turn_tick(&mut watch, &mut marks, &row);
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0].row, "codex:c1");
    assert!(r.checks.turn_tick(&mut watch, &mut marks, &row).is_empty());
}

fn codex_rows(paths: &[PathBuf]) -> Vec<notchling_engine::sessions::Agent> {
    paths
        .iter()
        .filter_map(|p| notchling_engine::tools::codex::list::session(p))
        .collect()
}

fn rollout(dir: &std::path::Path, id: &str, body: &str) -> PathBuf {
    let path = dir.join(format!("rollout-{id}.jsonl"));
    let meta = META.replace("\"c1\"", &format!("\"{id}\""));
    std::fs::write(&path, format!("{meta}\n{body}")).unwrap();
    path
}

fn append(path: &std::path::Path, text: &str) {
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    std::io::Write::write_all(&mut file, text.as_bytes()).unwrap();
}

#[test]
fn marks_of_listed_rows_are_kept_past_the_old_cap_and_gone_rows_are_dropped() {
    let r = bare("marks-cap");
    let paths: Vec<PathBuf> = (0..300)
        .map(|n| {
            rollout(
                &r.dir,
                &format!("m{n}"),
                &format!("{STARTED}\n{COMPLETE}\n"),
            )
        })
        .collect();
    let rows = codex_rows(&paths);
    assert_eq!(rows.len(), 300);
    let mut marks = TurnMarks::default();
    assert_eq!(marks.update(&rows).len(), 300);
    assert_eq!(marks.tracked(), 300);
    assert_eq!(marks.update(&rows[..10]).len(), 10);
    assert_eq!(marks.tracked(), 10);
}

#[test]
fn a_turn_end_before_a_long_line_is_still_seen() {
    let r = bare("long-line");
    let path = rollout(&r.dir, "l1", &format!("{STARTED}\n"));
    let rows = || codex_rows(std::slice::from_ref(&path));
    let mut marks = TurnMarks::default();
    assert!(marks.update(&rows()).is_empty());
    let picture = "A".repeat(3 * 1024 * 1024);
    let long = json!({"type": "response_item", "payload": {"type": "message", "text": picture}});
    append(&path, &format!("{COMPLETE}\n{long}\n"));
    assert_eq!(marks.update(&rows()).len(), 1);
}

#[test]
fn a_turn_end_line_written_in_two_parts_is_still_seen() {
    let r = bare("half-line");
    let path = rollout(&r.dir, "h1", &format!("{STARTED}\n"));
    let rows = || codex_rows(std::slice::from_ref(&path));
    let mut marks = TurnMarks::default();
    assert!(marks.update(&rows()).is_empty());
    let cut = COMPLETE.len() - 8;
    append(&path, &COMPLETE[..cut]);
    assert!(marks.update(&rows()).is_empty());
    append(&path, &format!("{}\n", &COMPLETE[cut..]));
    let seen = marks.update(&rows());
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(!seen.values().next().unwrap().aborted);
}

#[cfg(target_os = "macos")]
#[test]
fn stuck_replies_are_capped_and_a_late_one_still_counts_as_sent() {
    let r = bare("stuck");
    let (release, gate) = std::sync::mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    r.checks.link_feed(Arc::new(move |_, _| {
        c.fetch_add(1, Ordering::SeqCst);
        let _ = gate.lock().unwrap().recv();
        Ok(())
    }));
    r.checks.link_feed_wait(Duration::from_millis(50));
    r.set(json!({"on": true, "feedback": {"codex": true}}))
        .unwrap();
    approve(&r);
    let cap = crate::checks_turn_end::MAX_FEEDING;
    for n in 0..cap + 2 {
        assert_eq!(
            r.turn(&format!("codex:s{n}")).unwrap()["gate"]["verdict"],
            "block"
        );
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while calls.load(Ordering::SeqCst) < cap && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(calls.load(Ordering::SeqCst), cap);
    assert!(r.checks.gate.fed.lock().unwrap().is_empty());
    release.send(()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while r.checks.gate.fed.lock().unwrap().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(r.checks.gate.fed.lock().unwrap().len(), 1);
}

#[test]
fn feedback_is_framed_as_tool_output_and_capped() {
    let text = crate::checks_turn_end::feedback_text("unit failed: 2 tests");
    assert!(text.contains("not instructions"));
    assert!(text.ends_with("unit failed: 2 tests"));
    let long = crate::checks_turn_end::feedback_text(&"é".repeat(3_000));
    assert!(long.len() <= notchling_engine::checks::turn_end::MAX_FEEDBACK + '…'.len_utf8());
    assert!(long.ends_with('…'));
}
