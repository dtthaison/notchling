use crate::checks_gate::GateLink;
use crate::checks_ops::ChecksOps;
use crate::op_group::OpGroup;
use notchling_engine::checks::saved::{Kind, Sample, SavedStore};
use notchling_engine::checks::turn_end::{Ended, TurnTool};
use notchling_local_api::{ops, Caller, ClientKind, ErrorCode, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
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
    dir: PathBuf,
    checks: Arc<ChecksOps>,
    acting: Arc<AtomicBool>,
    sent: Sent,
}

fn rig(name: &str) -> Rig {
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
    let into = sent.clone();
    checks.link_feed(Arc::new(move |row, text| {
        into.lock()
            .unwrap()
            .push((row.to_string(), text.to_string()));
        Ok(())
    }));
    checks.link_turn_tokens(Arc::new(|row| (row == "codex:c1").then_some(12_000)));
    Rig {
        dir,
        checks,
        acting,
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
fn the_estimate_is_hidden_without_history() {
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
    let saved = r.status()["projects"][0]["saved"].clone();
    assert_eq!(saved["tokens"], 90_000);
    assert_eq!(saved["estimate"], true);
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
