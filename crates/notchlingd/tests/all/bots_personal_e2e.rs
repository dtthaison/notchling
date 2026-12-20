#![cfg(unix)]

use crate::common;

use common::verified::{run_helper, Session, Step, SESSION};
use common::{home, scratch, Daemon};
use notchling_local_api::{ops, Client, ClientError, ClientKind};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const HELPER: &str = "personal_helper_runs_commands_as_the_session_process";

#[test]
fn personal_helper_runs_commands_as_the_session_process() {
    run_helper();
}

fn a_session_outside_any_organization(tag: &str) -> (common::Dir, PathBuf, PathBuf) {
    let dir = scratch(tag);
    let root = dir.0.join("root");
    let home = home(&dir.0);
    let job = root.join("claude/jobs/j1");
    std::fs::create_dir_all(&job).unwrap();
    std::fs::write(
        job.join("state.json"),
        json!({
            "sessionId": "be50d36a-0000-4000-8000-000000000003",
            "resumeSessionId": SESSION,
            "cwd": "/nowhere/outside/any/organization",
            "name": "work",
            "state": "running",
        })
        .to_string(),
    )
    .unwrap();
    (dir, root, home)
}

fn as_session(root: &Path, home: &Path, args: &[&str]) -> Value {
    let steps = Session {
        root,
        home,
        helper: HELPER,
        bin: env!("CARGO_BIN_EXE_notchling"),
        folder: None,
        job: true,
        step_timeout: Duration::from_secs(60),
    }
    .run(&[Step::args(args)]);
    assert_eq!(steps.len(), 1, "{steps:?}");
    serde_json::from_str(steps[0]["out"].as_str().unwrap_or("")).unwrap_or(Value::Null)
}

fn app(root: &Path) -> Client {
    let mut app = Client::connect(&common::socket(root), ClientKind::App, "0.1.0").unwrap();
    app.set_timeout(Duration::from_secs(10));
    app
}

fn waiting_card(app: &mut Client, line: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let list = app.call(ops::CONSENT_LIST, json!({})).unwrap();
        let found = list["requests"].as_array().and_then(|rows| {
            rows.iter()
                .find(|r| {
                    r["kind"] == "bot_change"
                        && r["state"] == "waiting"
                        && r["change"]["action"] == line
                })
                .cloned()
        });
        if let Some(card) = found {
            return card;
        }
        assert!(Instant::now() < deadline, "no {line} card: {list}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn allow_on_the_card(app: &mut Client, card: &Value) -> Value {
    let id = card["id"].as_str().unwrap();
    let answered = app.call(
        ops::CONSENT_ANSWER,
        json!({"consentId": id, "decision": "allow"}),
    );
    match answered {
        Err(ClientError::Api(e)) => assert_eq!(
            e.data.as_ref().and_then(|d| d["reason"].as_str()),
            Some("app_only"),
            "{e:?}"
        ),
        other => panic!("the app applies a bot change on its card: {other:?}"),
    }
    let apply = &card["change"]["apply"];
    let mut args = apply["args"].clone();
    args["consentId"] = json!(id);
    app.call(apply["op"].as_str().unwrap(), args).unwrap()
}

fn state_of(app: &mut Client, id: &Value) -> String {
    let row = app.call(ops::CONSENT_GET, json!({"id": id})).unwrap();
    row["state"].as_str().unwrap_or("").to_string()
}

#[test]
fn an_agents_say_and_remember_run_only_after_the_owner_allows_the_card() {
    let (_dir, root, home) = a_session_outside_any_organization("personal-allow");
    common::install_fake_brain(
        &root,
        r#"{"role":"judge","picks":[{"tool":"agy","model":"fake","effort":"high"}]}"#,
        r#"{"ok":true,"session":"fake-1","reply":"Here is your week."}"#,
    );
    let _daemon = Daemon::start_for_app(&root, &home).warmed(&root);
    let mut app = app(&root);
    app.call("settings.set_switch", json!({"switch": "bots", "on": true}))
        .unwrap();
    app.call(ops::BOTS_PERSONAL_INSTALL, json!({})).unwrap();

    let said = as_session(
        &root,
        &home,
        &[
            "bot",
            "say",
            "assistant",
            "Plan my week",
            "--no-wait",
            "--json",
        ],
    );
    assert_ne!(said["error"]["reason"], "no_organization", "{said}");
    let card = waiting_card(&mut app, "say");
    let turns = app
        .call(ops::BOTS_TURNS, json!({"bot": "assistant"}))
        .unwrap();
    assert_eq!(turns["turns"].as_array().map(Vec::len), Some(0), "{turns}");
    let done = allow_on_the_card(&mut app, &card);
    assert_eq!(done["turn"]["text"], "Plan my week", "{done}");
    assert_eq!(done["turn"]["initiator"], "agent", "{done}");
    assert_eq!(state_of(&mut app, &card["id"]), "applied");
    assert_eq!(done["turn"]["brain"], "agy:active", "{done}");
    let id = done["turn"]["id"].clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let turns = app
            .call(ops::BOTS_TURNS, json!({"bot": "assistant"}))
            .unwrap();
        let turn = turns["turns"]
            .as_array()
            .and_then(|all| all.iter().find(|t| t["id"] == id).cloned())
            .unwrap_or(Value::Null);
        if turn["state"] == "answered" {
            assert_eq!(turn["reply"], "Here is your week.", "{turn}");
            break;
        }
        assert!(
            Instant::now() < deadline,
            "no reply from the fake brain: {turn}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    let log = std::fs::read_to_string(common::fake_brain_log(&root)).unwrap();
    let calls: Vec<&str> = log
        .lines()
        .filter_map(|l| l.strip_prefix("args: "))
        .collect();
    assert!(
        calls
            .iter()
            .any(|c| c.starts_with("delegate-models --for ") && c.ends_with(" --json")),
        "{log}"
    );
    let turn_call = calls
        .iter()
        .find(|c| c.starts_with("delegate agy "))
        .unwrap_or_else(|| panic!("no delegate call: {log}"));
    for part in [
        "--model fake",
        "--effort high",
        "--folder ",
        "--prompt-file ",
        "--json",
    ] {
        assert!(turn_call.contains(part), "{part} missing: {turn_call}");
    }
    assert!(!turn_call.contains("Plan my week"), "{turn_call}");
    assert!(
        log.lines()
            .any(|l| l.starts_with("prompt: ") && log.contains("Plan my week")),
        "{log}"
    );

    as_session(
        &root,
        &home,
        &[
            "bot",
            "memory",
            "propose",
            "assistant",
            "Likes green tea",
            "--json",
        ],
    );
    let card = waiting_card(&mut app, "remember");
    let done = allow_on_the_card(&mut app, &card);
    assert_eq!(done["applied"], true, "{done}");
    let memory = app
        .call(ops::BOTS_MEMORY_GET, json!({"bot": "assistant"}))
        .unwrap();
    assert_eq!(memory["entries"][0]["text"], "Likes green tea", "{memory}");
    assert_eq!(memory["staged"], json!([]), "{memory}");

    as_session(
        &root,
        &home,
        &[
            "bot",
            "memory",
            "propose",
            "assistant",
            "Likes coffee",
            "--json",
        ],
    );
    let card = waiting_card(&mut app, "remember");
    app.call(
        ops::CONSENT_ANSWER,
        json!({"consentId": card["id"], "decision": "deny"}),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let memory = app
            .call(ops::BOTS_MEMORY_GET, json!({"bot": "assistant"}))
            .unwrap();
        if memory["staged"] == json!([]) {
            break;
        }
        assert!(Instant::now() < deadline, "denied note kept: {memory}");
        std::thread::sleep(Duration::from_millis(100));
    }
}
