use super::*;

fn notchling_target(r: &Rig, id: &str) {
    r.dir.sessions.lock().unwrap().insert(
        id.to_string(),
        Target {
            id: id.to_string(),
            tool: "notchling",
            folder: "/work/a".to_string(),
            name: "agent session".to_string(),
            remote: false,
            state: TargetState::Running,
            also: Vec::new(),
        },
    );
}

#[test]
fn a_remote_notchling_agent_session_takes_nothing() {
    let r = rig("notchling-agent");
    let remote = "00000000000000a1/notchling:5a1b0001";
    for (op, args) in [
        (ops::SESSION_SAY, json!({"id": remote, "text": TEXT})),
        (ops::SESSION_HALT, json!({"id": remote, "how": "stop"})),
        (ops::SESSION_RESUME, json!({"id": remote})),
        (ops::SESSION_DISCARD, json!({"id": remote})),
    ] {
        let e = r.call(op, args).unwrap_err();
        assert_eq!(e.code, ErrorCode::BadRequest, "{op}");
        assert_eq!(reason(&e), "not_yet", "{op}");
    }
    assert_eq!(
        crate::every_session::tool_of("notchling:5a1b0001"),
        Some("notchling")
    );
    assert_eq!(r.cards(), 0);
    assert!(r.ops_run().is_empty());
}

#[test]
fn a_reply_to_a_notchling_agent_session_is_a_card_and_carries_its_delivery() {
    let r = rig("notchling-agent-say");
    let id = "notchling:5a1b0009";
    notchling_target(&r, id);
    let said = r
        .call(
            ops::SESSION_SAY,
            json!({"id": id, "text": TEXT, "delivery": "steer"}),
        )
        .unwrap();
    let card = r.card_of(&said);
    assert_eq!(r.allow(&card, "mac").state.as_str(), "applied");
    assert_eq!(r.ops_run(), [ops::SESSION_SEND]);
    let sent = r.calls.lock().unwrap()[0].1.clone();
    assert_eq!(sent["id"], id);
    assert_eq!(sent["text"], TEXT);
    assert_eq!(sent["delivery"], "steer");
    assert_eq!(sent["by"], "parent", "the verified caller owns the message");
}

#[test]
fn a_reply_to_a_notchling_agent_session_takes_queue_steer_or_nothing_else() {
    let r = rig("notchling-agent-delivery");
    let id = "notchling:5a1b0009";
    notchling_target(&r, id);
    let e = r
        .call(
            ops::SESSION_SAY,
            json!({"id": id, "text": TEXT, "delivery": "now"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    let said = r
        .call(
            ops::SESSION_SAY,
            json!({"id": id, "text": TEXT, "by": "forged"}),
        )
        .unwrap();
    let card = r.card_of(&said);
    r.allow(&card, "mac");
    let sent = r.calls.lock().unwrap()[0].1.clone();
    assert_eq!(sent.get("delivery"), None);
    assert_eq!(sent["by"], "parent", "a caller cannot name another owner");
}

#[test]
fn a_notchling_agent_session_is_stopped_interrupted_and_resumed_through_a_card() {
    let r = rig("notchling-agent-drive");
    let id = "notchling:5a1b0009";
    r.dir.sessions.lock().unwrap().insert(
        id.to_string(),
        Target {
            id: id.to_string(),
            tool: "notchling",
            folder: "/work/a".to_string(),
            name: "agent session".to_string(),
            remote: false,
            state: TargetState::Running,
            also: Vec::new(),
        },
    );
    for (args, op) in [
        (json!({"id": id, "how": "stop"}), ops::SESSION_STOP),
        (
            json!({"id": id, "how": "interrupt"}),
            ops::SESSION_INTERRUPT,
        ),
    ] {
        let said = r.call(ops::SESSION_HALT, args).unwrap();
        let card = r.card_of(&said);
        assert_eq!(r.allow(&card, "mac").state.as_str(), "applied", "{op}");
        assert_eq!(r.ops_run().last().map(String::as_str), Some(op));
    }
    let running = r.call(ops::SESSION_RESUME, json!({"id": id})).unwrap_err();
    assert_eq!(reason(&running), "usage");
    r.dir.sessions.lock().unwrap().get_mut(id).unwrap().state = TargetState::Ended;
    let said = r.call(ops::SESSION_RESUME, json!({"id": id})).unwrap();
    let card = r.card_of(&said);
    assert_eq!(r.allow(&card, "mac").state.as_str(), "applied");
    assert_eq!(
        r.ops_run(),
        [
            ops::SESSION_STOP,
            ops::SESSION_INTERRUPT,
            ops::SESSION_RESUME
        ]
    );
    assert_eq!(r.calls.lock().unwrap()[2].1, json!({"id": id}));
}

#[test]
fn a_bad_delivery_is_refused_for_every_tool_and_a_good_one_is_dropped_for_others() {
    let r = rig("delivery-other-tools");
    let id = "5a1b0010";
    r.dir.sessions.lock().unwrap().insert(
        id.to_string(),
        Target {
            id: id.to_string(),
            tool: "claude",
            folder: "/work/a".to_string(),
            name: "claude session".to_string(),
            remote: false,
            state: TargetState::Running,
            also: Vec::new(),
        },
    );
    let e = r
        .call(
            ops::SESSION_SAY,
            json!({"id": id, "text": TEXT, "delivery": "now"}),
        )
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::BadRequest);
    let said = r
        .call(
            ops::SESSION_SAY,
            json!({"id": id, "text": TEXT, "delivery": "steer"}),
        )
        .unwrap();
    let card = r.card_of(&said);
    r.allow(&card, "mac");
    assert_eq!(r.calls.lock().unwrap()[0].1.get("delivery"), None);
}
