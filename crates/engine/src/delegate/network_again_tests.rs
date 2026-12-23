use super::super::target;
use super::*;
use crate::delegate::options::Tool;
use crate::delegate::test_support::{rig, Rig};
use crate::delegate::watchdog::{watched, RealClock, Watchdog};
use crate::tools::acp::fake::FakeSpawner as AcpFake;
use crate::tools::codex::fake::FakeRun;
use std::sync::Arc;

const STARTED: &str = r#"{"type":"thread.started","thread_id":"019e-session-1"}"#;
const LOST: &str = r#"{"type":"turn.failed","error":{"message":"stream disconnected before completion: error sending request for url"}}"#;
const LIMIT: &str = r#"{"type":"turn.failed","error":{"message":"You've hit your usage limit."}}"#;
const MESSAGE: &str =
    r#"{"type":"item.completed","item":{"id":"i1","type":"agent_message","text":"All done."}}"#;
const DONE: &str = r#"{"type":"turn.completed","usage":{"input_tokens":8,"output_tokens":1}}"#;

fn go(rig: &Rig) -> (Outcome, String) {
    let mut err = Vec::new();
    let mut options = rig.options(Tool::Codex, "review this");
    options.timeout = Duration::from_secs(600);
    let outcome = target::of(Tool::Codex).run(&options, &rig.deps, &mut err);
    (outcome, String::from_utf8(err).unwrap())
}

#[test]
fn a_codex_job_the_network_cut_off_goes_on_in_the_same_conversation() {
    let rig = rig(AcpFake::new());
    rig.codex.push(FakeRun::ok(&[STARTED, LOST]).exiting(1));
    rig.codex.push(FakeRun::ok(&[STARTED, MESSAGE, DONE]));
    let (outcome, err) = go(&rig);
    assert_eq!((outcome.error, outcome.reply.as_str()), (None, "All done."));
    assert!(err.contains("connection dropped"), "{err}");
    let specs = rig.codex.specs();
    assert_eq!(specs.len(), 2);
    assert_eq!(&specs[1].args[..2], ["exec", "resume"]);
    assert!(specs[1].args.contains(&"019e-session-1".to_string()));
}

#[test]
fn a_codex_job_that_ended_for_another_reason_is_not_run_again() {
    let mut rig = rig(AcpFake::new());
    rig.codex.push(FakeRun::ok(&[STARTED, LIMIT]).exiting(1));
    let (outcome, err) = go(&rig);
    assert_eq!(
        (outcome.error.as_deref(), err.as_str()),
        (Some("You've hit your usage limit."), "")
    );
    assert_eq!(rig.codex.specs().len(), 1);

    rig.deps.continue_after_network = false;
    rig.codex.push(FakeRun::ok(&[STARTED, LOST]).exiting(1));
    let (outcome, _) = go(&rig);
    assert!(outcome.error.is_some());
    assert_eq!(rig.codex.specs().len(), 2, "the setting is off");
}

#[test]
fn a_cost_that_already_holds_the_earlier_run_is_not_added_twice() {
    assert_eq!(whole_cost(Some(0.5), Some(0.75)), Some(0.75));
    assert_eq!(whole_cost(Some(0.5), Some(0.25)), Some(0.75));
    assert_eq!(whole_cost(Some(0.5), None), Some(0.5));
}

#[test]
fn a_stop_ends_the_wait_at_once() {
    let rig = rig(AcpFake::new());
    rig.deps.stop.store(true, Ordering::SeqCst);
    let began = Instant::now();
    assert!(!wait(Duration::from_secs(30), &rig.deps));
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[test]
fn the_stall_watchdog_hears_a_job_that_waits_for_the_network() {
    let rig = rig(AcpFake::new());
    let dog = Arc::new(Watchdog::new(
        Duration::from_millis(400),
        Arc::new(RealClock::new()),
    ));
    let (scoped, guard) = watched(&rig.deps, &dog, Duration::from_millis(20));
    dog.heard();
    assert!(wait(Duration::from_millis(1500), &scoped));
    assert_eq!(dog.stalled(), None);
    drop(guard);
}

#[test]
fn files_and_warnings_of_the_cut_off_part_are_kept_once() {
    let rig = rig(AcpFake::new());
    let options = rig.options(Tool::Codex, "x");
    let runs = std::cell::Cell::new(0);
    let once = |_: &Options, _: &mut dyn Write| {
        runs.set(runs.get() + 1);
        let mut out = Outcome::new(Tool::Codex);
        out.session = Some("s-1".into());
        out.media = vec!["both.png".into(), format!("{}.png", runs.get())];
        out.warnings = vec!["careful".into()];
        out.error = (runs.get() == 1).then(|| "lost".to_string());
        out
    };
    let lost = |out: &Outcome| out.error.is_some();
    let mut long = options.clone();
    long.timeout = Duration::from_secs(600);
    let outcome = go_on(&long, &rig.deps, lost, &once, &mut Vec::new());
    assert_eq!(outcome.media, ["both.png", "1.png", "2.png"]);
    assert_eq!(outcome.warnings, ["careful"]);
}

#[test]
fn a_part_that_edited_files_counts_for_the_whole_job() {
    use EditEvidence::{Edited, NoEdits, Unknown};
    assert_eq!(edits(None, Some(NoEdits)), Some(Unknown));
    assert_eq!(edits(Some(Edited), Some(NoEdits)), Some(Unknown));
    assert_eq!(edits(Some(NoEdits), Some(NoEdits)), Some(NoEdits));
    assert_eq!(edits(Some(NoEdits), Some(Edited)), Some(Edited));
    assert_eq!(edits(Some(Edited), None), None);
}
