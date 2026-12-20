use super::*;
use crate::delegate::deps::Ended;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

fn with_checks(answer: Option<Ended>) -> (Rig, Arc<AtomicUsize>) {
    with_run(answer, FakeRun::ok(&[STARTED, MESSAGE, DONE]))
}

fn with_run(answer: Option<Ended>, run: FakeRun) -> (Rig, Arc<AtomicUsize>) {
    let mut rig = rig(AcpFake::new());
    rig.codex.push(run);
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    rig.deps.end_checks = Some(Arc::new(
        move |_folder: &std::path::Path, left: std::time::Duration, _stop: &AtomicBool| {
            assert!(left > std::time::Duration::ZERO);
            counted.fetch_add(1, Ordering::SeqCst);
            answer.clone()
        },
    ));
    (rig, calls)
}

#[test]
fn a_write_job_with_a_reply_whose_full_set_fails_is_done_and_needs_checks() {
    let (rig, calls) = with_checks(Some(Ended::Failed(
        "Checks failed: unit failed: 2 failed".into(),
    )));
    let ran = delegate(
        &rig,
        &["codex", "--write", "--json", "--", "fix", "it"],
        None,
    );
    assert_eq!(ran.code, 0, "{}", ran.err);
    let v: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["needsChecks"], true);
    assert_eq!(v["code"], CHECKS_FAILED);
    assert_eq!(v["checks"], "Checks failed: unit failed: 2 failed");
    assert_eq!(v["reply"], "Looks fine.");
    assert!(v.get("error").is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn the_text_of_a_job_that_needs_checks_ends_with_the_words_for_it() {
    let (rig, _) = with_checks(Some(Ended::Failed("Checks failed: unit failed".into())));
    let ran = delegate(&rig, &["codex", "--write", "--", "fix", "it"], None);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert!(ran.out.starts_with("Codex: done in "), "{}", ran.out);
    assert!(ran
        .out
        .contains("Checks failed: unit failed\nCode: checks_failed"));
    assert!(ran.out.trim_end().ends_with(&format!(
        "Looks fine.\n\n{}",
        notchling_locale::delegate::needs_checks()
    )));
}

#[test]
fn a_write_job_without_a_reply_whose_full_set_fails_exits_1_with_checks_failed() {
    let (rig, _) = with_run(
        Some(Ended::Failed("Checks failed: unit failed".into())),
        FakeRun::ok(&[STARTED, DONE]),
    );
    let ran = delegate(
        &rig,
        &["codex", "--write", "--json", "--", "fix", "it"],
        None,
    );
    assert_eq!(ran.code, 1, "{}", ran.out);
    let v: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert_eq!(v["ok"], false);
    assert!(v.get("needsChecks").is_none());
}

#[test]
fn a_crashed_write_job_stays_failed_and_never_runs_the_set() {
    let (rig, calls) = with_run(
        Some(Ended::Failed("Checks failed: unit failed".into())),
        FakeRun::ok(&[STARTED, r#"{"type":"error","message":"nope"}"#]).exiting(1),
    );
    let ran = delegate(
        &rig,
        &["codex", "--write", "--json", "--", "fix", "it"],
        None,
    );
    assert_eq!(ran.code, 1, "{}", ran.out);
    let v: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert_eq!(v["ok"], false);
    assert!(v.get("needsChecks").is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_green_full_set_or_no_approved_set_leaves_the_job_as_it_was() {
    for answer in [Some(Ended::Green), None] {
        let (rig, calls) = with_checks(answer);
        let ran = delegate(
            &rig,
            &["codex", "--write", "--json", "--", "fix", "it"],
            None,
        );
        assert_eq!(ran.code, 0, "{}", ran.err);
        let v: Value = serde_json::from_str(ran.out.trim()).unwrap();
        assert_eq!(v["ok"], true);
        assert!(v.get("code").is_none());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn a_set_that_does_not_apply_is_reported_as_skipped_and_the_job_passes() {
    let (rig, calls) = with_checks(Some(Ended::Skipped("not_approved".into())));
    let ran = delegate(
        &rig,
        &["codex", "--write", "--json", "--", "fix", "it"],
        None,
    );
    assert_eq!(ran.code, 0, "{}", ran.err);
    let v: Value = serde_json::from_str(ran.out.trim()).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["code"], CHECKS_SKIPPED);
    assert_eq!(v["checks"], "not_approved");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn no_checks_and_read_only_jobs_never_run_the_set() {
    let failed = || Some(Ended::Failed("Checks failed: x failed".into()));
    let (rig, calls) = with_checks(failed());
    let ran = delegate(
        &rig,
        &["codex", "--write", "--no-checks", "--", "fix", "it"],
        None,
    );
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let (rig, calls) = with_checks(failed());
    let ran = delegate(&rig, &["codex", "--", "review", "it"], None);
    assert_eq!(ran.code, 0, "{}", ran.err);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn no_checks_survives_the_round_trip_of_the_arguments() {
    let parsed = options::parse(
        &words(&["codex", "--write", "--no-checks", "--", "go"]),
        Path::new("/"),
        None,
    )
    .unwrap();
    assert!(parsed.no_checks);
    assert!(options::to_args(&parsed).contains(&"--no-checks".to_string()));
}

#[test]
fn every_tool_write_job_without_commands_takes_the_defaults() {
    assert!(takes_default_commands(Tool::Claude, true, false));
    assert!(takes_default_commands(Tool::Agy, true, false));
    assert!(takes_default_commands(Tool::Codex, true, false));
    assert!(!takes_default_commands(Tool::Codex, false, false));
    assert!(!takes_default_commands(Tool::Claude, false, false));
    assert!(!takes_default_commands(Tool::Claude, true, true));
}
