use super::*;

fn agent_target(id: &str, state: TargetState) -> Target {
    Target {
        id: id.to_string(),
        tool: "notchling",
        folder: "/work/a".to_string(),
        name: "agent session".to_string(),
        remote: false,
        state,
        also: Vec::new(),
    }
}

#[test]
fn removing_a_notchling_agent_session_opens_its_card_and_runs_the_remove() {
    let r = rig("notchling-remove");
    let id = "notchling:5a1b0001";
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert(id.to_string(), agent_target(id, TargetState::Ended));
    let said = r.call(ops::SESSION_DISCARD, json!({"id": id})).unwrap();
    let card = r.card_of(&said);
    assert_eq!(r.allow(&card, "mac").state.as_str(), "applied");
    assert_eq!(r.ops_run(), [ops::SESSION_REMOVE]);
    assert_eq!(r.calls.lock().unwrap()[0].1, json!({"id": id}));
}

#[test]
fn a_running_notchling_agent_session_is_refused_before_any_card() {
    let r = rig("notchling-remove-running");
    let id = "notchling:5a1b0002";
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert(id.to_string(), agent_target(id, TargetState::Running));
    let e = r.call(ops::SESSION_DISCARD, json!({"id": id})).unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    assert_eq!(reason(&e), "usage");
    assert!(!e.message.contains("Replying"), "{}", e.message);
    assert_eq!(r.cards(), 0);
}

#[test]
fn what_an_agent_session_cannot_do_is_not_called_replying() {
    let r = rig("notchling-words");
    let id = "notchling:5a1b0003";
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert(id.to_string(), agent_target(id, TargetState::Ended));
    let remote = "00000000000000a1/notchling:5a1b0003";
    for (op, args) in [
        (ops::SESSION_HALT, json!({"id": remote, "how": "stop"})),
        (ops::SESSION_RESUME, json!({"id": remote})),
    ] {
        let e = r.call(op, args).unwrap_err();
        assert_eq!(reason(&e), "not_yet", "{op}");
        assert!(!e.message.contains("Replying"), "{op}: {}", e.message);
    }
    let said = r
        .call(ops::SESSION_SAY, json!({"id": remote, "text": TEXT}))
        .unwrap_err();
    assert_eq!(reason(&said), "not_yet");
    assert!(!said.message.contains("Replying"), "{}", said.message);
}

#[path = "session_notchling_options_tests.rs"]
mod notchling_options;

#[test]
fn an_agents_own_child_notchling_session_is_resumed_only_through_a_card() {
    let r = rig("notchling-child-resume");
    let id = "notchling:5a1b000a";
    r.dir
        .sessions
        .lock()
        .unwrap()
        .insert(id.to_string(), agent_target(id, TargetState::Ended));
    r.make_child(id, "parent");
    let said = r.call(ops::SESSION_RESUME, json!({"id": id})).unwrap();
    assert_ne!(said["free"], json!(true), "{said}");
    assert!(r.ops_run().is_empty(), "nothing ran before the answer");
    assert_eq!(r.cards(), 1);
    let card = r.card_of(&said);
    assert_eq!(r.allow(&card, "mac").state.as_str(), "applied");
    assert_eq!(r.ops_run(), [ops::SESSION_RESUME]);
}
