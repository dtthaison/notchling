use super::setup_parts_review_tests::{FakeBuilder, Gate};
use super::setup_queue_tests::{allow, rig_of, row};
use super::setup_room_tests::{linked, seat, sweep, waiting, waits_behind, Limits};
use crate::bots_review_real::MakeDeps;
use crate::checks_mistakes_build::{delegate_args, Launcher, Pick, Picker};
use crate::cluster_dispatch_delegate::{DelegateRunner, RealDelegate};
use crate::delegate_claude_seat::ClaudeCall;
use notchling_engine::delegate::options::Tool;
use notchling_engine::settings::Settings;
use notchling_engine::tools::codex::fake::{FakeRun, FakeSpawner};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

const FMT: &str = "rust.rustfmt";
const DENY: &str = "rust.clippy-deny";
const CLAUDE_OFF: &str = "Claude is off for delegated work in Settings → Delegation.";

pub(super) struct Seats {
    pub(super) refusal: Mutex<Option<Value>>,
    asked: Mutex<Vec<String>>,
}

impl Seats {
    fn count(&self, op: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|a| *a == op).count()
    }
}

pub(super) fn seats(refusal: Option<Value>) -> (Arc<Seats>, ClaudeCall) {
    let seats = Arc::new(Seats {
        refusal: Mutex::new(refusal),
        asked: Mutex::default(),
    });
    let held = seats.clone();
    let call: ClaudeCall = Arc::new(move |op, _| {
        held.asked.lock().unwrap().push(op.to_string());
        let refused = held.refusal.lock().unwrap().clone();
        Ok(match (op, refused) {
            ("delegate.claude_account", Some(refused)) => json!({ "refused": refused }),
            ("delegate.claude_account", None) => {
                json!({"id": "acct-1", "email": "b***@x***.com", "job": "job-1", "masked": true})
            }
            _ => json!({"ok": true}),
        })
    });
    (seats, call)
}

pub(super) fn on_claude(
    limits: &Arc<Limits>,
    spawner: &Arc<FakeSpawner>,
    call: ClaudeCall,
) -> RealDelegate {
    let (inner, claude) = (limits.deps(true), spawner.clone());
    let binary = limits.root.join("claude");
    let make: MakeDeps = Arc::new(move |stop| {
        let mut deps = inner(stop);
        deps.claude = claude.clone();
        deps.claude_binary = Some(binary.clone());
        deps
    });
    RealDelegate::with_deps(limits.root.join("records"), limits.root.clone(), make)
        .with_account(call)
}

pub(super) fn built() -> FakeRun {
    let mut run = FakeRun::ok(&[
        r#"{"type":"system","subtype":"init","tools":[],"mcp_servers":[]}"#,
        r#"{"type":"result","subtype":"success","is_error":false,"result":"Built."}"#,
    ]);
    run.pid = Some(4242);
    run
}

#[test]
fn setup_jobs_run_where_claude_is_the_only_tool_with_room() {
    let r = rig_of("claude-only", &FakeBuilder::new(0, Gate::open()), false);
    let limits = Limits::new(&r, &["a"], vec![(Tool::Claude, vec![seat("a", 0.0)])]);
    limits.files(true);
    allow(&r, &[FMT, DENY]);
    let refused = json!({"code": "limit_reached", "message": "c@x.com is at its limit."});
    let (seats, call) = seats(Some(refused));
    let spawner = Arc::new(FakeSpawner::new());
    let runner = Arc::new(on_claude(&limits, &spawner, call));
    let ops = linked(&r, runner, limits.picker());
    sweep(&ops);
    assert!(spawner.specs().is_empty());
    waits_behind(&r, &[DENY, FMT], "c***@x***.com is at its limit.");

    *seats.refusal.lock().unwrap() = None;
    spawner.push(built());
    spawner.push(built());
    sweep(&ops);
    assert_eq!(spawner.specs().len(), 2);
    assert!(waiting(&r).is_empty());
    for id in [FMT, DENY] {
        assert_eq!(row(&r, id).builder.unwrap().tool, "claude");
    }
    assert_eq!(seats.count("delegate.claude_account"), 3);
    assert_eq!(seats.count("delegate.claude_started"), 2);
    assert_eq!(seats.count("delegate.claude_done"), 2);
}

fn turn_claude_off(limits: &Limits) {
    let mut store = Settings::open(&limits.root.join("settings.json")).unwrap();
    store.set("delegateClaude", json!(false)).unwrap();
}

#[test]
fn a_waiting_job_says_that_claude_is_turned_off() {
    let builder = FakeBuilder::new(0, Gate::open());
    let r = rig_of("claude-off", &builder, false);
    let limits = Limits::new(&r, &["a"], vec![(Tool::Claude, vec![seat("a", 0.0)])]);
    limits.files(true);
    turn_claude_off(&limits);
    allow(&r, &[FMT]);
    let ops = linked(&r, builder.clone(), limits.picker());
    sweep(&ops);
    assert!(builder.jobs().is_empty());
    waits_behind(&r, &[FMT], "gpt-6-sol: limit reached");
    waits_behind(&r, &[FMT], CLAUDE_OFF);
}

#[test]
fn a_tool_asked_for_by_name_says_that_it_is_turned_off() {
    let r = rig_of("named-off", &FakeBuilder::new(0, Gate::open()), false);
    let limits = Limits::new(&r, &["a"], vec![(Tool::Claude, vec![seat("a", 0.0)])]);
    turn_claude_off(&limits);
    let launcher = Launcher::new(None, None);
    let picker: Arc<dyn Picker> = limits.picker();
    assert!(launcher.picker.set(picker).is_ok());
    for pick in [
        launcher.pick(Some("claude")),
        launcher.pick_with_room(Some("claude")),
    ] {
        let why = pick.unwrap_err();
        assert!(why.contains(CLAUDE_OFF), "{why}");
    }
    let why = launcher.pick(Some("other")).unwrap_err();
    assert!(!why.contains(CLAUDE_OFF), "{why}");
}

#[test]
fn a_mistakes_build_that_got_no_account_leaves_its_reason() {
    let r = rig_of("mistake-seat", &FakeBuilder::new(0, Gate::open()), false);
    let limits = Limits::new(&r, &["a"], Vec::new());
    let refused = json!({"code": "signed_out", "message": "c@x.com is signed out."});
    let (_, call) = seats(Some(refused));
    let spawner = Arc::new(FakeSpawner::new());
    let runner = on_claude(&limits, &spawner, call);
    let brief = limits.root.join("brief.md");
    std::fs::write(&brief, "make a check").unwrap();
    let pick: Pick = ("claude".into(), "opus".into(), "high".into());
    let (code, _, err) = runner.run(&delegate_args(&pick, &r.project, &brief, "f1"));
    assert_eq!(code, 1);
    assert_eq!(err.lines().last(), Some("c***@x***.com is signed out."));
    assert!(spawner.specs().is_empty());
}
