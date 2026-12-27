use super::*;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_string()).collect()
}

#[test]
fn consent_takes_an_id_cancel_takes_cancel_and_an_id_and_consents_takes_nothing() {
    let get = parse(
        &words(&["c1", "--wait", "--timeout", "30", "--json"]),
        false,
    )
    .unwrap();
    assert_eq!(get.sub, Sub::Get("c1".into()));
    assert!(get.wait && get.json);
    assert_eq!(get.timeout, Duration::from_secs(30));
    let cancel = parse(&words(&["cancel", "c1"]), false).unwrap();
    assert_eq!(cancel.sub, Sub::Cancel("c1".into()));
    assert_eq!(parse(&words(&[]), true).unwrap().sub, Sub::List);
    assert!(parse(&words(&[]), false).is_err());
    assert!(parse(&words(&["c1"]), true).is_err());
    assert!(parse(&words(&["c1", "--odd"]), false).is_err());
    assert!(parse(&words(&["c1", "--timeout", "soon"]), false).is_err());
}

#[test]
fn the_exit_follows_the_requests_state() {
    for (state, exit) in [
        ("applied", 0),
        ("waiting", 6),
        ("opened", 6),
        ("applying", 6),
        ("denied", 5),
        ("cancelled", 5),
        ("expired", 124),
        ("failed", 1),
        ("withdrawn", 1),
    ] {
        assert_eq!(exit_of(state), exit, "{state}");
    }
}

#[test]
fn a_request_that_still_waits_is_a_pending_error_that_carries_it() {
    let request = json!({"id": "c1", "kind": "setting", "target": "limitMode", "state": "waiting"});
    let failure = failure_of(&request, ops::CONSENT_GET);
    assert_eq!(failure.exit, contract::PENDING);
    assert_eq!(failure.reason, "needs_consent");
    assert_eq!(failure.request, Some(request));
    assert!(failure.line().ends_with("(pending)"), "{}", failure.line());
}

#[test]
fn a_deny_with_a_note_prints_the_note_exits_denied_and_the_json_carries_it() {
    let request = json!({"id": "c1", "kind": "switch", "target": "machines", "state": "denied",
                         "note": "call it build-box-2 instead"});
    let failure = failure_of(&request, ops::CONSENT_GET);
    assert_eq!(failure.exit, 5);
    assert_eq!(failure.reason, "denied");
    assert_eq!(
        failure.message,
        "The user denied this and asked for a change: call it build-box-2 instead"
    );
    assert!(failure
        .line()
        .contains("asked for a change: call it build-box-2 instead"));
    assert_eq!(
        failure.to_value()["error"]["request"]["note"],
        "call it build-box-2 instead"
    );
    let plain = failure_of(&json!({"id": "c1", "state": "denied"}), ops::CONSENT_GET);
    assert_eq!(plain.message, "The user denied this request.");
}

fn applied(result: Value) -> Value {
    json!({"id": "c1", "kind": "session", "target": "a", "state": "applied", "result": result})
}

#[test]
fn an_applied_start_whose_first_message_was_lost_is_a_failure_that_names_the_reply() {
    let start = |queued: Value| json!({"session": "s1", "started": true, "messageQueued": queued});
    let lost = failure_in(&applied(start(json!(false))), ops::CONSENT_GET).expect("a failure");
    assert_eq!(lost.exit, contract::FAILED);
    assert_eq!(lost.reason, "failed");
    let human = lost.human.clone().unwrap();
    assert!(human.contains("wasn't delivered"), "{human}");
    assert!(human.contains("session reply s1"), "{human}");
    let told = lost.to_value();
    let error = &told["error"];
    assert_eq!(error["exit"], contract::FAILED);
    assert_eq!(error["request"]["result"]["session"], "s1");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("session reply <id>"), "{message}");
    for fine in [start(json!(true)), start(Value::Null), Value::Null] {
        assert_eq!(failure_in(&applied(fine), ops::CONSENT_GET), None);
    }
    let waits = failure_in(&json!({"id": "c1", "state": "waiting"}), ops::CONSENT_GET);
    assert_eq!(waits.expect("a failure").exit, contract::PENDING);
}

#[test]
fn a_continue_whose_handoff_was_lost_names_the_new_session_and_not_a_placeholder() {
    let handoff = |queued: bool| {
        let result = json!({"jobId": "j2", "continuedFrom": "s1", "handoff": true,
            "messageQueued": queued});
        applied(result)
    };
    let lost = failure_in(&handoff(false), ops::SESSION_CONTINUE).expect("a failure");
    assert_eq!(lost.exit, contract::FAILED);
    let human = lost.human.clone().unwrap();
    assert!(human.contains("session reply j2"), "{human}");
    assert!(human.contains("handoff"), "{human}");
    assert!(!human.contains("<id>"), "{human}");
    assert!(!human.contains("first message"), "{human}");
    let told = lost.to_value();
    let message = told["error"]["message"].as_str().unwrap();
    assert!(message.contains("handoff"), "{message}");
    assert!(message.contains("jobId"), "{message}");
    assert_eq!(told["error"]["request"]["result"]["jobId"], "j2");
    for fine in [handoff(true), applied(json!({"jobId": "j2"}))] {
        assert_eq!(failure_in(&fine, ops::SESSION_CONTINUE), None, "{fine}");
    }
}
