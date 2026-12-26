use super::*;
use crate::delegate::deps::ClaudeTarget;
use crate::delegate::options::Tool;
use crate::delegate::test_support::{rig, Rig};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::fake::FakeRun;
use std::sync::Mutex;
use std::time::Duration;

const INIT: &str =
    r#"{"type":"system","subtype":"init","session_id":"s-1","model":"claude-opus-9"}"#;
const LOST_LINE: &str = r#"{"type":"result","subtype":"success","is_error":true,"session_id":"s-1","result":"API Error: Can't reach the API server — check your internet or DNS (ENOTFOUND)","total_cost_usd":0.5}"#;
const DROPPED: &str = r#"{"type":"result","subtype":"success","is_error":true,"session_id":"s-1","terminal_reason":"api_error","api_error_status":null,"api_error":"connection_failed","result":"API Error: Connection dropped (ECONNRESET). Check the proxy set in HTTPS_PROXY, then try again.","total_cost_usd":0}"#;
const DONE: &str = r#"{"type":"result","subtype":"success","is_error":false,"session_id":"s-1","result":"All done.","total_cost_usd":0.75}"#;
const LIMIT: &str = r#"{"type":"result","subtype":"success","is_error":true,"session_id":"s-1","result":"You've hit your weekly limit"}"#;

fn claude_rig() -> (Rig, Arc<Mutex<Vec<Option<String>>>>) {
    let mut rig = rig(AcpFake::new());
    rig.deps.claude_target = Some(ClaudeTarget {
        account: "acct-1".into(),
        email: "b@example.com".into(),
        masked: false,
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

const FOR_EVER: [Duration; 1] = [Duration::from_secs(1_000_000)];

fn go(rig: &Rig, waits: &'static [Duration]) -> (Outcome, String) {
    let mut deps = rig.deps.clone();
    deps.network_waits = waits;
    let mut err = Vec::new();
    let mut options = rig.options(Tool::Claude, "review this");
    options.timeout = Duration::from_secs(600);
    let outcome = run(&options, &deps, &mut err);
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
fn what_claude_code_calls_a_lost_connection_counts_whatever_the_words_are() {
    let reworded = DROPPED.replace(
        "Connection dropped (ECONNRESET)",
        "Words of a later version",
    );
    let idle = reworded.replace("connection_failed", "stream_idle_timeout");
    let slow = reworded.replace("connection_failed", "request_timeout");
    let slept = reworded.replace("connection_failed", "computer_slept");
    for line in [DROPPED, &reworded, &idle, &slow, &slept] {
        let (rig, _) = claude_rig();
        rig.claude.push(FakeRun::ok(&[INIT, line]));
        rig.claude.push(FakeRun::ok(&[INIT, DONE]));
        let (outcome, _) = go(&rig, &[Duration::ZERO]);
        assert_eq!(
            (outcome.error, outcome.reply.as_str()),
            (None, "All done."),
            "{line}"
        );
    }
    let certificate = reworded.replace("connection_failed", "tls_cert_invalid");
    let unknown = reworded.replace("connection_failed", "a_kind_of_a_later_version");
    for line in [&certificate, &unknown] {
        let (rig, _) = claude_rig();
        rig.claude.push(FakeRun::ok(&[INIT, line]));
        assert!(!lost(&go(&rig, &[Duration::ZERO]).0), "{line}");
        assert_eq!(rig.claude.specs().len(), 1, "{line}");
    }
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
    go(&rig, &FOR_EVER);
    assert_eq!(rig.claude.specs().len(), 1);
}

#[test]
fn only_errors_that_waiting_can_mend_are_waited_for() {
    let mut outcome = Outcome::new(Tool::Claude);
    for (error, waits) in [
        (
            "API Error: Connection lost mid-response. The response above may be incomplete.",
            true,
        ),
        (
            "API Error: No internet route — check your connection or VPN (EHOSTUNREACH)",
            true,
        ),
        ("API Error: Unable to connect to API (ECONNRESET)", true),
        ("API Error: Connection dropped (ECONNRESET).", true),
        (
            "API Error: Unable to connect to API. Check your internet connection",
            true,
        ),
        (
            "API Error: Unable to connect to API: SSL certificate verification failed",
            false,
        ),
        (
            "API Error: Unable to connect to API: Self-signed certificate detected",
            false,
        ),
        ("The tests failed: Connection refused", false),
    ] {
        outcome.error = Some(error.into());
        assert_eq!(lost(&outcome), waits, "{error}");
    }
}
