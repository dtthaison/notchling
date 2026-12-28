use super::*;
use crate::turn_failures::TurnFailures;
use notchling_engine::sessions::{Agent, AgentGroup};

const WHY: &str = "quota for sk-ant-api03-abcdefghijklmnopqrstuvwxyz012345 is used up";

fn idle_row() -> Agent {
    let mut agent = notchling_engine::tools::codex::list::finished("fresh-1", "n", "/w", None, 0);
    agent.id = "agy:fresh-1".to_owned();
    agent.group = AgentGroup::Completed;
    agent
}

fn refusing(at_once: bool, why: &'static str) -> notchling_engine::tools::acp::fake::Responder {
    let asked = Mutex::new(None);
    Arc::new(move |m: &Value, p: &FakeHandle| {
        let reply = |result: Value| {
            p.push(&json!({"jsonrpc": "2.0", "id": m["id"], "result": result}));
        };
        let refuse = |id: &Value| {
            p.push(&json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32000, "message": why}}));
        };
        match m["method"].as_str() {
            Some("initialize") => reply(json!({"protocolVersion": 1})),
            Some("session/new") => reply(json!({"sessionId": "fresh-1"})),
            Some("session/prompt") if at_once => refuse(&m["id"]),
            Some("session/prompt") => *asked.lock().unwrap() = Some(m["id"].clone()),
            Some("session/cancel") => {
                if let Some(id) = asked.lock().unwrap().take() {
                    refuse(&id);
                }
            }
            _ => {}
        }
    })
}

fn started(at_once: bool) -> (Rig, Arc<TurnFailures>) {
    started_with(at_once, WHY)
}

fn started_with(at_once: bool, why: &'static str) -> (Rig, Arc<TurnFailures>) {
    let spawner = FakeSpawner::with_responder(refusing(at_once, why));
    let rig = rig_with(true, spawner, Some("/fake/agy"));
    let failures = Arc::new(TurnFailures::default());
    rig.ops.attach_failures(failures.clone());
    let folder = rig.folder.to_string_lossy().into_owned();
    rig.call(SEND, json!({"draft_folder": folder, "text": "Build it"}))
        .unwrap();
    (rig, failures)
}

fn ended(rig: &Rig) -> Value {
    rig.change("turn_ended");
    rig.room
        .named(topics::SESSION_CHANGED)
        .into_iter()
        .find(|d| d["change"] == "turn_ended")
        .unwrap()
}

#[test]
fn a_failed_turns_reason_is_masked_and_kept_for_the_row() {
    let (rig, failures) = started(true);
    let told = ended(&rig)["error"].as_str().expect("why").to_owned();
    assert!(told.starts_with("quota for "), "{told}");
    assert!(!told.contains("sk-ant-api03-abcdefgh"), "{told}");
    assert_eq!(failures.of(&idle_row()), Some(told));
}

#[test]
fn a_long_reason_is_clipped_in_the_event_and_the_row() {
    let page: &'static str = "<p>oops</p> ".repeat(400).leak();
    let (rig, failures) = started_with(true, page);
    let told = ended(&rig)["error"].as_str().expect("why").to_owned();
    assert!(told.chars().count() <= 301, "{}", told.chars().count());
    assert!(told.ends_with('\u{2026}'), "{told}");
    assert_eq!(failures.of(&idle_row()), Some(told));
}

#[test]
fn a_turn_the_user_stops_has_no_reason_even_if_the_tool_answers_with_an_error() {
    let (rig, failures) = started(false);
    rig.change("turn_started");
    rig.call(CANCEL, json!({"id": "agy:fresh-1"})).unwrap();
    assert_eq!(ended(&rig)["error"], Value::Null);
    assert_eq!(failures.of(&idle_row()), None);
}

#[test]
fn stopping_the_session_turning_sessions_off_or_quitting_leaves_no_reason() {
    let ways: [fn(&Rig); 3] = [
        |rig| {
            rig.ops.stop_session(&json!({"id": "agy:fresh-1"})).unwrap();
        },
        |rig| {
            rig.acting.set(false);
            rig.ops.acting_off();
        },
        |rig| {
            rig.ops.stop_waiting();
            rig.ops.close();
        },
    ];
    for (n, stop) in ways.iter().enumerate() {
        let (rig, failures) = started(false);
        rig.change("turn_started");
        stop(&rig);
        assert_eq!(ended(&rig)["error"], Value::Null, "way {n}");
        assert_eq!(failures.of(&idle_row()), None, "way {n}");
    }
}
