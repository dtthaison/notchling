use crate::acting_ops_tests::FakeRoom;
use crate::checks_mistakes::card_id;
use crate::checks_ops::ChecksOps;
use crate::inbox_ops::InboxOps;
use crate::op_group::OpGroup;
use notchling_engine::checks::ledger::{DAY_MS, DECLINE_DAYS};
use notchling_engine::checks::runner::{RunResult, StepResult, Verdict};
use notchling_engine::inbox::{ActionId, State};
use notchling_local_api::{ops, Caller, ClientKind, OpSpec, Tier};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

const T0: i64 = 1_800_000_000_000;

fn agent() -> Caller {
    Caller {
        tier: Tier::Agent,
        client: ClientKind::Cli,
        peer: None,
        pid: Some(1),
    }
}

fn temp(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("nl-checks-mistakes-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("project")).ok();
    std::fs::create_dir_all(dir.join("data")).ok();
    std::fs::create_dir_all(dir.join("inbox")).ok();
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

struct Rig {
    dir: PathBuf,
    checks: Arc<ChecksOps>,
    inbox: Arc<InboxOps>,
    now: Arc<AtomicI64>,
}

impl Rig {
    fn project(&self) -> String {
        self.dir.join("project").display().to_string()
    }

    fn call(&self, op: &str, args: Value) -> Value {
        self.checks.call(&agent(), op, &args).unwrap()
    }

    fn record(&self, session: &str) -> Value {
        self.call(
            ops::CHECKS_MISTAKES_RECORD,
            json!({"path": self.project(), "source": "ci", "tool": "clippy", "code": "needless_borrow", "session": session}),
        )
    }
}

fn rig(name: &str) -> Rig {
    let dir = temp(name);
    let now = Arc::new(AtomicI64::new(T0));
    let n = now.clone();
    let clock: crate::checks_ops::Clock = Arc::new(move || n.load(Ordering::SeqCst));
    let checks = ChecksOps::with_data(clock.clone(), Some(&dir.join("data")), None);
    let inbox = InboxOps::with_clock(dir.join("inbox"), Arc::new(FakeRoom::default()), clock);
    checks.link_inbox(inbox.clone());
    Rig {
        dir,
        checks,
        inbox,
        now,
    }
}

fn open_card(rig: &Rig, id: &str) -> bool {
    rig.inbox
        .items()
        .iter()
        .any(|i| i.id == id && i.state == State::Open)
}

#[test]
fn ops_have_their_tiers() {
    let r = rig("tiers");
    assert_eq!(
        r.checks.spec(ops::CHECKS_MISTAKES_LIST),
        Some(OpSpec::AGENT_READ)
    );
    assert_eq!(
        r.checks.spec(ops::CHECKS_MISTAKES_PROPOSE),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(
        r.checks.spec(ops::CHECKS_MISTAKES_RECORD),
        Some(OpSpec::AGENT_ACTS)
    );
    assert_eq!(
        r.checks.spec(ops::CHECKS_MISTAKES_ANSWER),
        Some(OpSpec::APP)
    );
}

#[test]
fn the_third_hit_in_two_sessions_raises_one_card() {
    let r = rig("raise");
    assert_eq!(r.record("a")["card"], Value::Null);
    assert_eq!(r.record("a")["card"], Value::Null);
    let third = r.record("b");
    let id = card_id(&r.project(), "clippy:needless_borrow");
    assert_eq!(third["card"], json!(id));
    assert!(open_card(&r, &id));
    assert_eq!(r.record("c")["card"], Value::Null);
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({"path": r.project()}));
    assert_eq!(list["mistakes"][0]["state"], "proposed");
    assert_eq!(list["mistakes"][0]["count"], 4);
    assert_eq!(list["mistakes"][0]["card"], json!(id));
}

#[test]
fn not_now_on_the_card_waits_thirty_days() {
    let r = rig("notnow");
    r.record("a");
    r.record("b");
    r.record("a");
    let id = card_id(&r.project(), "clippy:needless_borrow");
    r.inbox.decide(&id, ActionId::Choice2, "mac").unwrap();
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(list["mistakes"][0]["state"], "declined");
    r.now
        .store(T0 + DECLINE_DAYS * DAY_MS - 1, Ordering::SeqCst);
    r.record("a");
    assert_eq!(r.record("b")["card"], Value::Null);
    r.now.store(T0 + DECLINE_DAYS * DAY_MS, Ordering::SeqCst);
    assert_eq!(r.record("a")["card"], json!(id));
}

#[test]
fn write_it_saves_the_brief() {
    let r = rig("write");
    r.record("a");
    let reply = r
        .checks
        .call(
            &agent(),
            ops::CHECKS_MISTAKES_ANSWER,
            &json!({"path": r.project(), "fingerprint": "clippy:needless_borrow", "answer": "write"}),
        )
        .unwrap();
    assert_eq!(reply["mistake"]["state"], "accepted");
    let path = reply["brief"].as_str().unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("clippy:needless_borrow"));
    assert!(text.contains("-D clippy::needless_borrow"));
}

#[test]
fn propose_raises_below_the_threshold_and_bad_args_are_refused() {
    let r = rig("propose");
    r.record("a");
    let reply = r.call(
        ops::CHECKS_MISTAKES_PROPOSE,
        json!({"path": r.project(), "fingerprint": "clippy:needless_borrow"}),
    );
    assert_eq!(reply["mistake"]["state"], "proposed");
    assert!(reply["card"].is_string());
    let bad = r.checks.call(
        &agent(),
        ops::CHECKS_MISTAKES_RECORD,
        &json!({"path": r.project(), "source": "nope", "tool": "x", "code": "y"}),
    );
    assert!(bad.is_err());
    let none = r.checks.call(
        &agent(),
        ops::CHECKS_MISTAKES_RECORD,
        &json!({"path": r.project()}),
    );
    assert!(none.is_err());
}

#[test]
fn a_failed_gate_run_feeds_the_ledger() {
    let r = rig("gate");
    let result = RunResult {
        set: "fast".to_string(),
        verdict: Verdict::Fail,
        ms: 1,
        sandboxed: true,
        network: false,
        steps: vec![StepResult {
            id: "unit".to_string(),
            layer: None,
            verdict: Verdict::Fail,
            exit: Some(101),
            ms: 1,
            output: "test parse::tests::bom ... FAILED\n".to_string(),
            output_cut: false,
        }],
    };
    r.checks.feed_gate(&r.project(), "s1", &result);
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({"path": r.project()}));
    assert_eq!(
        list["mistakes"][0]["fingerprint"],
        "cargo-test:parse::tests::bom"
    );
    assert_eq!(list["mistakes"][0]["source"], json!(["gate"]));
    let one = r.call(
        ops::CHECKS_MISTAKES_LIST,
        json!({"path": r.project(), "fingerprint": "cargo-test:parse::tests::bom"}),
    );
    assert!(one["mistakes"][0]["brief"]
        .as_str()
        .unwrap()
        .contains("bom"));
}

#[test]
fn train_ejections_raise_the_card_on_the_next_sweep() {
    let r = rig("train");
    let data = r.dir.join("data");
    for pr in [1, 2, 3] {
        crate::checks_mistakes::note_ejected(
            &data,
            "me/app",
            1_800_000_000,
            pr,
            "rust-clippy failed",
        );
    }
    let list = r.call(ops::CHECKS_MISTAKES_LIST, json!({}));
    assert_eq!(list["mistakes"][0]["state"], "proposed");
    let id = card_id("me/app", "ci:rust-clippy failed");
    assert!(open_card(&r, &id));
}
