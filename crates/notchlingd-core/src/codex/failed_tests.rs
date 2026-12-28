use super::*;
use crate::turn_failures::TurnFailures;
use notchling_engine::sessions::Agent;
use notchling_engine::tools::codex::plan::ExitInfo;

const WHY: &str = "bad key sk-ant-api03-abcdefghijklmnopqrstuvwxyz012345";

fn idle_row() -> Agent {
    notchling_engine::tools::codex::list::finished(SESSION, "n", "/w", None, 0)
}

#[test]
fn a_failed_turns_reason_is_masked_and_kept_until_the_next_turn() {
    let s = setup("failed-kept", true);
    let failures = Arc::new(TurnFailures::default());
    s.ops.attach_failures(failures.clone());
    let line = json!({"type": "turn.failed", "error": {"message": WHY}}).to_string();
    s.spawner.push(FakeRun::ok(&[&line]).exiting(1));
    let mut stopped = FakeRun::held(&[r#"{"type":"turn.started"}"#]);
    stopped.on_interrupt = ExitInfo {
        code: Some(1),
        signaled: false,
    };
    s.spawner.push(stopped);
    let id = format!("codex:{SESSION}");
    s.call(ops::CODEX_SEND, json!({"id": id, "text": "hi"}))
        .expect("sent");
    let turns = s.wait_named("codex.turn", 2);
    let told = turns[1]["error"].as_str().expect("why").to_owned();
    assert!(told.starts_with("bad key "), "{told}");
    assert!(!told.contains("sk-ant-api03-abcdefgh"), "{told}");
    s.idle();
    assert_eq!(failures.of(&idle_row()), Some(told));

    s.call(ops::CODEX_SEND, json!({"id": id, "text": "again"}))
        .expect("sent");
    s.wait_named("codex.turn", 3);
    assert_eq!(failures.of(&idle_row()), None);
    s.call(ops::CODEX_STOP, json!({"id": id})).expect("stopped");
    let turns = s.wait_named("codex.turn", 4);
    assert_eq!(turns[3]["state"], json!("ended"), "{turns:?}");
    s.idle();
    assert_eq!(failures.of(&idle_row()), None);
}

#[test]
fn a_long_reason_is_clipped_in_the_event_and_the_row() {
    let s = setup("failed-long", true);
    let failures = Arc::new(TurnFailures::default());
    s.ops.attach_failures(failures.clone());
    let page = format!("{WHY} {}", "<p>oops</p> ".repeat(400));
    let line = json!({"type": "turn.failed", "error": {"message": page}}).to_string();
    s.spawner.push(FakeRun::ok(&[&line]).exiting(1));
    let id = format!("codex:{SESSION}");
    s.call(ops::CODEX_SEND, json!({"id": id, "text": "hi"}))
        .expect("sent");
    let turns = s.wait_named("codex.turn", 2);
    let told = turns[1]["error"].as_str().expect("why").to_owned();
    assert!(told.chars().count() <= 301, "{}", told.chars().count());
    assert!(told.starts_with("bad key "), "{told}");
    assert!(told.ends_with('\u{2026}'), "{told}");
    s.idle();
    assert_eq!(failures.of(&idle_row()), Some(told));
}
