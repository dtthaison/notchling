use super::tests::{setup, Setup, SESSION};
use super::*;
use crate::acting_ops_tests::code;
use notchling_engine::tools::codex::fake::FakeRun;

const STARTED: &str =
    r#"{"type":"thread.started","thread_id":"019a5c3e-new0-7bbb-8ccc-000000000002"}"#;
const NEW_SESSION: &str = "019a5c3e-new0-7bbb-8ccc-000000000002";
const DONE: &str = r#"{"type":"turn.completed","usage":{}}"#;

fn has_chrome_server(s: &Setup, index: usize) -> bool {
    s.spawner.specs()[index]
        .args
        .iter()
        .any(|a| a.contains("mcp_servers.notchling_chrome"))
}

fn saved_chrome(s: &Setup) -> Value {
    let file = notchling_engine::tools::codex::chrome_store::file(&s.dir.0.join("data"));
    serde_json::from_slice(&std::fs::read(file).expect("saved")).expect("json")
}

fn send(s: &Setup, text: &str) {
    s.spawner.push(FakeRun::ok(&[DONE]));
    s.call(
        ops::CODEX_SEND,
        json!({"id": format!("codex:{SESSION}"), "text": text}),
    )
    .expect("sent");
    s.idle();
}

#[test]
fn codex_chrome_changes_the_next_turn_and_is_saved_with_the_session() {
    let s = setup("chrome-op", true);
    let reply = s
        .call(
            ops::CODEX_CHROME,
            json!({"id": format!("codex:{SESSION}"), "on": true}),
        )
        .expect("set");
    assert_eq!(reply["on"], json!(true));
    assert_eq!(reply["applies"], json!("next_turn"));
    assert_eq!(saved_chrome(&s)["sessions"][SESSION], json!(true));
    send(&s, "go");
    assert!(has_chrome_server(&s, 0));
    s.call(
        ops::CODEX_CHROME,
        json!({"id": format!("codex:{SESSION}"), "on": false}),
    )
    .expect("set");
    send(&s, "again");
    assert!(!has_chrome_server(&s, 1));
    assert_eq!(saved_chrome(&s)["sessions"][SESSION], json!(false));
}

#[test]
fn codex_chrome_needs_a_known_session_and_a_choice() {
    let s = setup("chrome-bad", true);
    let unknown = s.call(
        ops::CODEX_CHROME,
        json!({"id": "codex:019a5c3e-zzzz-7bbb-8ccc-000000000009", "on": true}),
    );
    assert_eq!(code(unknown).0, ErrorCode::BadRequest);
    let no_choice = s.call(ops::CODEX_CHROME, json!({"id": format!("codex:{SESSION}")}));
    assert_eq!(code(no_choice).0, ErrorCode::BadRequest);
}

#[test]
fn a_new_session_started_with_chrome_keeps_the_choice_in_the_file() {
    let s = setup("chrome-new", true);
    s.spawner.push(FakeRun::ok(&[STARTED, DONE]));
    s.call(
        ops::CODEX_SEND,
        json!({"draft_folder": s.work(), "text": "hi", "chrome": true}),
    )
    .expect("sent");
    s.idle();
    assert!(has_chrome_server(&s, 0));
    assert_eq!(saved_chrome(&s)["sessions"][NEW_SESSION], json!(true));
}

#[test]
fn the_chrome_state_of_a_codex_session_reads_its_choice() {
    let s = setup("chrome-state", true);
    let id = json!({"id": format!("codex:{SESSION}")});
    let before = s.ops.chrome_report(&id).expect("known");
    assert_eq!(before["offered"], json!(true));
    assert_eq!(before["detected"]["on"], json!(false));
    s.call(
        ops::CODEX_CHROME,
        json!({"id": format!("codex:{SESSION}"), "on": true}),
    )
    .expect("set");
    assert_eq!(
        s.ops.chrome_report(&id).expect("known")["detected"]["on"],
        json!(true)
    );
    let other = json!({"id": "codex:019a5c3e-zzzz-7bbb-8ccc-000000000009"});
    assert!(s.ops.chrome_report(&other).is_none());
    assert!(s.ops.chrome_report(&json!({"id": "job-a"})).is_none());
}
