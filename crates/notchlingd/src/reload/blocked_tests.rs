use super::{job_a, live};
use crate::reload_ops::{Hosts, LiveHosts};
use notchling_engine::control::FakeLauncher;
use serde_json::json;
use std::sync::Arc;

fn at_the_prompt(state: &std::path::Path, status: &str) {
    let sessions = state.parent().unwrap().parent().unwrap().parent().unwrap();
    let sessions = sessions.join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let pid = std::process::id();
    std::fs::write(
        sessions.join(format!("{pid}.json")),
        json!({"pid": pid, "jobId": "abcd1234", "status": status}).to_string(),
    )
    .unwrap();
}

const BLOCKED: &str = r#"{"state":"blocked","detail":"Should I read the brief?","tempo":"active","template":"bg","respawnFlags":["--chrome","--model","opus"],"inFlight":{"tasks":0}}"#;

#[test]
fn a_background_session_waiting_for_its_next_message_is_restarted_after_its_turn() {
    let launcher = Arc::new(FakeLauncher::new());
    let (_d, ops, state) = live("blocked-idle", launcher.clone(), BLOCKED);
    at_the_prompt(&state, "idle");
    let hosts = LiveHosts::new(&ops);
    let mut host = hosts.host(&job_a(&ops));
    assert!(!host.turn_running());
    assert!(!host.dialog_open());
    assert_eq!(host.restart(), Ok(true));
    let commands = launcher.commands();
    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0].argv, ["claude", "respawn", "abcd1234"]);
}

#[test]
fn a_background_session_with_a_dialog_open_still_waits() {
    let launcher = Arc::new(FakeLauncher::new());
    let (_d, ops, state) = live("blocked-waiting", launcher.clone(), BLOCKED);
    at_the_prompt(&state, "waiting");
    let hosts = LiveHosts::new(&ops);
    let mut host = hosts.host(&job_a(&ops));
    assert!(host.dialog_open());
    assert_eq!(host.restart(), Ok(false));
    assert!(launcher.commands().is_empty());
}
