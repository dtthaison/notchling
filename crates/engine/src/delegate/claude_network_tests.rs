use super::*;
use crate::delegate::deps::ClaudeTarget;
use crate::delegate::options::Tool;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::fake::FakeRun;
use std::sync::Mutex;

const INIT: &str =
    r#"{"type":"system","subtype":"init","session_id":"s-1","model":"claude-opus-9"}"#;
const LOST_LINE: &str = r#"{"type":"result","subtype":"success","is_error":true,"session_id":"s-1","result":"API Error: Can't reach the API server — check your internet or DNS (ENOTFOUND)","total_cost_usd":0.5}"#;
const DONE: &str = r#"{"type":"result","subtype":"success","is_error":false,"session_id":"s-1","result":"All done.","total_cost_usd":0.25}"#;
const LIMIT: &str = r#"{"type":"result","subtype":"success","is_error":true,"session_id":"s-1","result":"You've hit your weekly limit"}"#;

fn claude_rig() -> (Rig, Arc<Mutex<Vec<Option<String>>>>) {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(ClaudeTarget {
        account: "acct-1".into(),
        email: "b@example.com".into(),
        config_dir: None,
        job: "job-1".into(),
        reason: None,
    });
    let reports = Arc::new(Mutex::new(Vec::new()));
    let seen = reports.clone();
    rig.deps.claude_done = Some(Arc::new(move |_, outcome| {
        seen.lock().unwrap().push(outcome.error.clone());
    }));
    (rig, reports)
}

fn go(rig: &Rig, waits: &[Duration]) -> (Outcome, String) {
    let mut err = Vec::new();
    let options = rig.options(Tool::Claude, "review this");
    let outcome = run(&options, &rig.deps, waits, &mut err);
    (outcome, String::from_utf8(err).unwrap())
}

#[test]
fn a_job_the_network_cut_off_goes_on_in_the_same_conversation() {
    let (rig, reports) = claude_rig();
    rig.claude.push(FakeRun::ok(&[INIT, LOST_LINE]));
    rig.claude.push(FakeRun::ok(&[INIT, DONE]));
    let (outcome, err) = go(&rig, &[Duration::ZERO; 3]);
    assert_eq!((outcome.error, outcome.reply.as_str()), (None, "All done."));
    assert_eq!(outcome.cost_usd, Some(0.75));
    assert!(err.contains("connection dropped"), "{err}");
    let specs = rig.claude.specs();
    assert_eq!(specs.len(), 2);
    assert!(specs[1].args.windows(2).any(|w| w == ["--resume", "s-1"]));
    let prompt = specs[1].stdin.as_deref().unwrap();
    assert!(prompt.starts_with("The network dropped") && !prompt.contains("review this"));
    assert_eq!(*reports.lock().unwrap(), [None], "the job ends once");
}

#[test]
fn a_network_that_stays_away_ends_the_job_with_the_reason() {
    let (rig, reports) = claude_rig();
    for _ in 0..3 {
        rig.claude.push(FakeRun::ok(&[INIT, LOST_LINE]));
    }
    let (outcome, _) = go(&rig, &[Duration::ZERO; 2]);
    assert!(lost(&outcome));
    assert_eq!(rig.claude.specs().len(), 3);
    assert_eq!(reports.lock().unwrap().len(), 1);
}

#[test]
fn a_limit_a_stop_and_a_short_deadline_do_not_wait() {
    let (rig, _) = claude_rig();
    rig.claude.push(FakeRun::ok(&[INIT, LIMIT]));
    assert!(!lost(&go(&rig, &[Duration::ZERO]).0));
    assert_eq!(rig.claude.specs().len(), 1);

    let (mut rig, _) = claude_rig();
    rig.deps.continue_after_network = false;
    rig.claude.push(FakeRun::ok(&[INIT, LOST_LINE]));
    go(&rig, &[Duration::ZERO]);
    assert_eq!(rig.claude.specs().len(), 1, "the setting is off");

    let (rig, _) = claude_rig();
    rig.claude.push(FakeRun::ok(&[INIT, LOST_LINE]));
    go(&rig, &[Duration::from_secs(1_000_000)]);
    assert_eq!(rig.claude.specs().len(), 1);

    let stop = AtomicBool::new(true);
    let began = Instant::now();
    assert!(!wait(Duration::from_secs(30), &stop));
    assert!(began.elapsed() < Duration::from_secs(5));
}
