use super::inbox::wire_item;
use super::model::{Control, SessionState};
use super::test_support::*;
use notchling_engine::inbox::{ActionId, Kind, State};
use serde_json::{json, Value};

fn events(io: &RecordingIo, from: usize) -> Vec<Value> {
    io.texts()[from..]
        .iter()
        .map(|t| serde_json::from_str(t).expect("json"))
        .collect()
}

#[test]
fn phone_lists_inbox() {
    let rig = Rig::new();
    rig.backend.with(|s| {
        s.inbox = vec![
            inbox_item("a", Kind::SecretApproval),
            inbox_item("b", Kind::LimitNotice),
        ];
        s.inbox[1].state = State::Answered;
    });
    let (connection, io, _) = rig.login("test-phone");
    rig.send(&connection, r#"{"id":5,"op":"inbox.list"}"#);
    let reply = io.last_json();
    assert!(is_ok(&reply));
    assert_eq!(reply["id"], json!(5));
    let list = data(&reply);
    assert_eq!(list["unread"], json!(1));
    let ids: Vec<_> = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|i| i["id"].clone())
        .collect();
    assert_eq!(ids, [json!("a"), json!("b")]);
    assert_eq!(list["items"][0]["actions"][0]["id"], json!("allow_once"));
    assert_eq!(list["items"][0]["actions"][0]["primary"], json!(true));
    assert!(list["items"][0].get("open").is_none());
}

#[test]
fn an_open_item_says_whether_it_needs_the_user() {
    let asks = wire_item(&inbox_item("a", Kind::SecretApproval));
    assert_eq!(asks.needs_you, Some(true));
    let mut told = inbox_item("b", Kind::LimitNotice);
    assert_eq!(wire_item(&told).needs_you, Some(false));
    told.state = State::Answered;
    assert_eq!(wire_item(&told).needs_you, None);
}

#[test]
fn phone_answers_an_open_item() {
    let rig = Rig::new();
    rig.backend
        .with(|s| s.inbox = vec![inbox_item("a", Kind::SecretApproval)]);
    let (connection, io, _) = rig.login("test-phone");
    rig.send(
        &connection,
        r#"{"id":6,"op":"inbox.answer","itemId":"a","action":"deny"}"#,
    );
    assert_eq!(
        data(&io.last_json()),
        json!({"answered": true, "state": "answered", "answer": "deny"})
    );
    assert_eq!(
        rig.backend.with(|s| s.inbox_answers.clone()),
        [("a".to_string(), ActionId::Deny)]
    );
    assert!(rig
        .audit
        .recent()
        .iter()
        .any(|e| e.op == "inbox.answer:deny"));
}

#[test]
fn a_note_from_the_phone_is_refused_and_nothing_is_answered() {
    let rig = Rig::new();
    rig.backend
        .with(|s| s.inbox = vec![inbox_item("a", Kind::SecretApproval)]);
    let (connection, io, _) = rig.login("test-phone");
    rig.send(
        &connection,
        r#"{"id":6,"op":"inbox.answer","itemId":"a","action":"deny","note":"call it b2"}"#,
    );
    let reply = io.last_json().to_string();
    assert!(
        reply.contains("Notes from the phone aren't on yet."),
        "{reply}"
    );
    assert!(rig.backend.with(|s| s.inbox_answers.clone()).is_empty());
    assert!(rig
        .audit
        .recent()
        .iter()
        .any(|e| e.op == "inbox.answer:refused:note"));
    assert!(rig.audit.recent().iter().all(|e| !e.op.contains("call it")));
}

#[test]
fn the_phone_may_allow_a_secret() {
    let rig = Rig::new();
    rig.backend.with(|s| {
        s.inbox = vec![
            inbox_item("a", Kind::SecretApproval),
            inbox_item("b", Kind::SecretApproval),
        ];
    });
    let (connection, io, _) = rig.login("test-phone");
    for (item, action) in [("a", "allow_once"), ("b", "allow_always")] {
        rig.send(
            &connection,
            &format!(r#"{{"id":6,"op":"inbox.answer","itemId":"{item}","action":"{action}"}}"#),
        );
        assert_eq!(
            data(&io.last_json()),
            json!({"answered": true, "state": "answered", "answer": action})
        );
    }
    assert_eq!(
        rig.backend.with(|s| s.inbox_answers.clone()),
        [
            ("a".to_string(), ActionId::AllowOnce),
            ("b".to_string(), ActionId::AllowAlways)
        ]
    );
    let ops: Vec<String> = rig.audit.recent().iter().map(|e| e.op.clone()).collect();
    assert!(ops.contains(&"inbox.answer:allow_once".to_string()));
    assert!(ops.contains(&"inbox.answer:allow_always".to_string()));
}

#[test]
fn every_refused_phone_answer_is_audited_with_its_reason() {
    let rig = Rig::new();
    rig.backend.with(|s| {
        s.inbox = vec![
            inbox_item("a", Kind::SecretApproval),
            inbox_item("r", Kind::SecretRequest),
            inbox_item("t", Kind::SecretApproval),
        ];
        s.inbox[2].state = State::Answered;
        s.inbox[2].answer = Some(ActionId::Deny);
    });
    let (connection, _io, _) = rig.login("test-phone");
    let refused = [
        (
            r#"{"id":1,"op":"inbox.answer","itemId":"r","action":"open"}"#,
            "open",
        ),
        (
            r#"{"id":2,"op":"inbox.answer","itemId":"a","action":"nope"}"#,
            "invalid",
        ),
        (
            r#"{"id":3,"op":"inbox.answer","itemId":"zzz","action":"deny"}"#,
            "not_found",
        ),
        (
            r#"{"id":4,"op":"inbox.answer","itemId":"t","action":"allow_once"}"#,
            "not_taken",
        ),
    ];
    for (body, reason) in refused {
        rig.send(&connection, body);
        let last = rig.audit.recent().first().map(|e| e.op.clone());
        assert_eq!(
            last,
            Some(format!("inbox.answer:refused:{reason}")),
            "{body}"
        );
    }
    rig.backend.with(|s| s.acting_off = true);
    rig.send(
        &connection,
        r#"{"id":5,"op":"inbox.answer","itemId":"a","action":"allow_once"}"#,
    );
    let last = rig.audit.recent().first().map(|e| e.op.clone());
    assert_eq!(last.as_deref(), Some("inbox.answer:refused:acting_off"));
    assert!(rig.audit.recent().iter().all(|e| e.session.is_none()));
}

#[test]
fn the_phone_still_allows_what_is_not_a_secret() {
    let rig = Rig::new();
    rig.backend.with(|s| {
        let mut item = inbox_item("n", Kind::Notice);
        item.actions = vec![notchling_engine::inbox::Action {
            id: ActionId::AllowOnce,
            label: "Allow Once".into(),
            primary: true,
        }];
        s.inbox = vec![item];
    });
    let (connection, io, _) = rig.login("test-phone");
    rig.send(
        &connection,
        r#"{"id":8,"op":"inbox.answer","itemId":"n","action":"allow_once"}"#,
    );
    assert_eq!(data(&io.last_json())["answered"], json!(true));
}

#[test]
fn phone_answer_first_wins() {
    let rig = Rig::new();
    rig.backend.with(|s| {
        s.inbox = vec![inbox_item("a", Kind::SecretApproval)];
        s.inbox[0].state = State::Answered;
        s.inbox[0].answer = Some(ActionId::Deny);
        s.inbox[0].answered_by = Some("mac".into());
    });
    let (connection, io, _) = rig.login("test-phone");
    rig.send(
        &connection,
        r#"{"id":7,"op":"inbox.answer","itemId":"a","action":"deny"}"#,
    );
    let reply = io.last_json();
    assert!(is_ok(&reply));
    assert_eq!(
        data(&reply),
        json!({"answered": false, "state": "answered", "answer": "deny"})
    );
    assert!(rig.backend.with(|s| s.inbox_answers.is_empty()));
}

#[test]
fn phone_cannot_open_the_secret_form() {
    let rig = Rig::new();
    rig.backend
        .with(|s| s.inbox = vec![inbox_item("r", Kind::SecretRequest)]);
    let (connection, io, _) = rig.login("test-phone");
    rig.send(
        &connection,
        r#"{"id":8,"op":"inbox.answer","itemId":"r","action":"open"}"#,
    );
    assert_eq!(error_code(&io.last_json()), Some("invalid"));
    rig.send(
        &connection,
        r#"{"id":9,"op":"inbox.answer","itemId":"r","action":"cancel"}"#,
    );
    assert_eq!(data(&io.last_json())["answered"], json!(true));
}

#[test]
fn a_bad_inbox_answer_is_refused() {
    let rig = Rig::new();
    rig.backend
        .with(|s| s.inbox = vec![inbox_item("a", Kind::SecretApproval)]);
    let (connection, io, _) = rig.login("test-phone");
    for (body, code) in [
        (r#"{"id":1,"op":"inbox.answer","action":"deny"}"#, "invalid"),
        (
            r#"{"id":2,"op":"inbox.answer","itemId":"a","action":"nope"}"#,
            "invalid",
        ),
        (
            r#"{"id":3,"op":"inbox.answer","itemId":"a","action":"done"}"#,
            "invalid",
        ),
        (
            r#"{"id":4,"op":"inbox.answer","itemId":"zzz","action":"deny"}"#,
            "not_found",
        ),
    ] {
        rig.send(&connection, body);
        assert_eq!(error_code(&io.last_json()), Some(code), "{body}");
    }
    assert!(rig.backend.with(|s| s.inbox_answers.is_empty()));
}

#[test]
fn inbox_is_pushed_to_subscribers() {
    let rig = Rig::new();
    rig.backend
        .with(|s| s.inbox = vec![inbox_item("a", Kind::SecretApproval)]);
    let (connection, io, _) = rig.login("test-phone");
    rig.send(&connection, r#"{"id":2,"op":"subscribe","inbox":true}"#);
    assert!(is_ok(&io.last_json()));
    let mark = io.texts().len();

    rig.hub.tick(rig.backend.as_ref());
    let first = events(&io, mark);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["event"], json!("inbox"));
    assert_eq!(first[0]["item"]["id"], json!("a"));

    let mark = io.texts().len();
    rig.hub.tick(rig.backend.as_ref());
    assert_eq!(io.texts().len(), mark, "nothing changed, nothing pushed");

    rig.backend.with(|s| {
        s.inbox[0].state = State::Answered;
        s.inbox[0].answer = Some(ActionId::Deny);
        s.inbox.push(inbox_item("b", Kind::Notice));
    });
    rig.hub.tick(rig.backend.as_ref());
    let changed = events(&io, mark);
    let ids: Vec<_> = changed.iter().map(|e| e["item"]["id"].clone()).collect();
    assert_eq!(ids, [json!("a"), json!("b")]);
    assert_eq!(changed[0]["item"]["state"], json!("answered"));

    let mark = io.texts().len();
    rig.backend.with(|s| s.inbox.remove(0));
    rig.hub.tick(rig.backend.as_ref());
    let removed = events(&io, mark);
    assert_eq!(removed, [json!({"event": "inbox", "removed": "a"})]);
}

#[test]
fn a_change_of_blocking_alone_pushes_the_item() {
    let rig = Rig::new();
    rig.backend
        .with(|s| s.inbox = vec![inbox_item("a", Kind::Consent)]);
    let (connection, io, _) = rig.login("test-phone");
    rig.send(&connection, r#"{"id":2,"op":"subscribe","inbox":true}"#);
    rig.hub.tick(rig.backend.as_ref());
    let mark = io.texts().len();
    rig.hub.tick(rig.backend.as_ref());
    assert_eq!(io.texts().len(), mark);

    rig.backend.with(|s| {
        s.inbox[0].blocking = Some(true);
        s.inbox[0].waiting_since = Some(7);
        s.inbox[0].waiter = Some(notchling_engine::inbox::Waiter::Cli);
    });
    rig.hub.tick(rig.backend.as_ref());
    let pushed = events(&io, mark);
    assert_eq!(pushed.len(), 1);
    assert_eq!(pushed[0]["event"], json!("inbox"));
    assert_eq!(pushed[0]["item"]["blocking"], json!(true));
    assert_eq!(pushed[0]["item"]["waitingSince"], json!(7));
    assert_eq!(pushed[0]["item"]["waiter"], json!("cli"));
}

#[test]
fn the_new_item_fields_reach_the_wire_in_camel_case_and_stay_off_when_empty() {
    use notchling_engine::inbox::{AlertAction, Outcome, OutcomeState, Place};
    let mut item = inbox_item("a", Kind::Consent);
    let bare = serde_json::to_value(wire_item(&item)).unwrap();
    for field in [
        "blocking",
        "waitingSince",
        "waiter",
        "alertActions",
        "note",
        "outcome",
        "place",
    ] {
        assert!(bare.get(field).is_none(), "{field}");
    }
    item.alert_actions = vec![AlertAction::OpenForm, AlertAction::Cancel];
    item.note = Some("later".to_string());
    item.outcome = Some(Outcome {
        state: OutcomeState::Failed,
        reason: Some("nothing changed".to_string()),
        at_ms: 3,
    });
    item.place = Some(Place {
        machine: Some("n1".to_string()),
        machine_name: Some("build".to_string()),
        session: Some("s1".to_string()),
        session_name: Some("fix".to_string()),
        branch: Some("main".to_string()),
    });
    let full = serde_json::to_value(wire_item(&item)).unwrap();
    assert_eq!(full["alertActions"], json!(["open_form", "cancel"]));
    assert_eq!(full["note"], json!("later"));
    assert_eq!(
        full["outcome"],
        json!({"state": "failed", "reason": "nothing changed", "atMs": 3})
    );
    assert_eq!(
        full["place"],
        json!({"machine": "n1", "machineName": "build", "session": "s1", "sessionName": "fix", "branch": "main"})
    );
}

#[test]
fn old_phone_without_inbox_is_unaffected() {
    let rig = Rig::new();
    rig.backend.with(|s| {
        s.sessions = vec![session("s1", Control::ConsolePty, SessionState::Running)];
        s.inbox = vec![inbox_item("a", Kind::SecretApproval)];
    });
    let (connection, io, _) = rig.login("old-phone");
    rig.send(&connection, r#"{"id":2,"op":"subscribe","sessions":true}"#);
    assert!(is_ok(&io.last_json()));
    let mark = io.texts().len();
    rig.backend.with(|s| {
        s.inbox.push(inbox_item("b", Kind::Notice));
        s.inbox[0].state = State::Expired;
    });
    rig.hub.tick(rig.backend.as_ref());
    rig.backend.with(|s| s.inbox.clear());
    rig.hub.tick(rig.backend.as_ref());
    assert_eq!(
        io.texts().len(),
        mark,
        "no inbox frame reaches an old phone"
    );
    for line in io.texts() {
        assert!(!line.contains("\"inbox\""), "{line}");
    }
    rig.send(&connection, r#"{"id":3,"op":"sessions.list"}"#);
    assert!(is_ok(&io.last_json()));
}

#[test]
fn unsubscribe_stops_inbox_pushes() {
    let rig = Rig::new();
    let (connection, io, _) = rig.login("test-phone");
    rig.send(&connection, r#"{"id":2,"op":"subscribe","inbox":true}"#);
    rig.send(&connection, r#"{"id":3,"op":"unsubscribe"}"#);
    let mark = io.texts().len();
    rig.backend
        .with(|s| s.inbox = vec![inbox_item("a", Kind::Notice)]);
    rig.hub.tick(rig.backend.as_ref());
    assert_eq!(io.texts().len(), mark);
}

#[test]
fn the_wire_item_leaves_out_what_the_phone_never_uses() {
    let mut item = inbox_item("r", Kind::SecretRequest);
    item.open = Some(json!({"form": "secret"}));
    item.answered_by = Some("mac".into());
    let wire = serde_json::to_value(wire_item(&item)).expect("json");
    assert!(wire.get("open").is_none());
    assert_eq!(wire["answeredBy"], json!("mac"));
    assert_eq!(wire["kind"], json!("secret_request"));
    assert_eq!(wire["createdMs"], json!(item.created_ms));
}

#[test]
fn inbox_answer_refused_while_acting_is_off() {
    let rig = Rig::new();
    rig.backend.with(|s| {
        s.inbox = vec![inbox_item("a", Kind::SecretApproval)];
        s.acting_off = true;
    });
    let (connection, io, _) = rig.login("test-phone");
    for action in ["allow_once", "deny"] {
        rig.send(
            &connection,
            &format!(r#"{{"id":6,"op":"inbox.answer","itemId":"a","action":"{action}"}}"#),
        );
        let reply = io.last_json();
        assert_eq!(error_code(&reply), Some("invalid"));
        assert_eq!(reply["error"]["message"], json!(super::live::ACTING_OFF));
    }
    assert_eq!(rig.backend.with(|s| s.inbox_answer_calls), 0);
    assert!(rig
        .audit
        .recent()
        .iter()
        .filter(|e| e.op.starts_with("inbox"))
        .all(|e| e.op == "inbox.answer:refused:acting_off"));
    rig.send(&connection, r#"{"id":7,"op":"inbox.list"}"#);
    assert!(is_ok(&io.last_json()));
}

#[test]
fn a_second_inbox_subscribe_pushes_nothing_new_and_removals_still_arrive() {
    let rig = Rig::new();
    rig.backend.with(|s| {
        s.inbox = vec![
            inbox_item("a", Kind::SecretApproval),
            inbox_item("b", Kind::Notice),
        ];
    });
    let (connection, io, _) = rig.login("test-phone");
    rig.send(&connection, r#"{"id":2,"op":"subscribe","inbox":true}"#);
    rig.hub.tick(rig.backend.as_ref());
    let mark = io.texts().len();

    rig.send(&connection, r#"{"id":3,"op":"subscribe","inbox":true}"#);
    let mark = mark + 1;
    rig.hub.tick(rig.backend.as_ref());
    assert_eq!(io.texts().len(), mark, "nothing new after a resubscribe");

    rig.backend.with(|s| s.inbox.remove(0));
    rig.send(
        &connection,
        r#"{"id":4,"op":"subscribe","inbox":true,"sessions":true}"#,
    );
    let mark = io.texts().len();
    rig.hub.tick(rig.backend.as_ref());
    let removed: Vec<_> = events(&io, mark)
        .into_iter()
        .filter(|e| e["event"] == json!("inbox"))
        .collect();
    assert_eq!(removed, [json!({"event": "inbox", "removed": "a"})]);
}

#[test]
fn the_audit_records_which_action_the_phone_took() {
    let rig = Rig::new();
    rig.backend
        .with(|s| s.inbox = vec![inbox_item("a", Kind::SecretApproval)]);
    let (connection, _io, _) = rig.login("test-phone");
    rig.send(
        &connection,
        r#"{"id":6,"op":"inbox.answer","itemId":"a","action":"deny"}"#,
    );
    assert!(rig
        .audit
        .recent()
        .iter()
        .any(|e| e.op == "inbox.answer:deny"));
}

#[test]
fn the_answer_runs_as_the_phone_that_sent_it() {
    let rig = Rig::new();
    rig.backend
        .with(|s| s.inbox = vec![inbox_item("a", Kind::SecretApproval)]);
    let (connection, _io, _) = rig.login("test-phone");
    let device = connection.device().unwrap().id;
    rig.send(
        &connection,
        r#"{"id":6,"op":"inbox.answer","itemId":"a","action":"deny"}"#,
    );
    assert_eq!(
        rig.backend.with(|s| s.inbox_answer_devices.clone()),
        [Some(device)]
    );
    assert!(notchling_events::scope::current().actor.is_none());
}

#[test]
fn an_older_phone_sees_the_same_verdict_card_without_the_verdict_field() {
    let mut card = notchling_engine::inbox::Item {
        id: "verify-post:octo/hello#5:1".into(),
        kind: notchling_engine::inbox::Kind::Consent,
        title: "Post the verdict on octo/hello #5?".into(),
        detail: "Reproduced.\n\nMoves it to Todo".into(),
        ..Default::default()
    };
    card.open = Some(serde_json::json!({"url": "https://github.com/octo/hello/issues/5"}));
    let before = serde_json::to_value(wire_item(&card)).unwrap();
    card.open.as_mut().unwrap()["verdict"] = serde_json::json!({
        "repo": "octo/hello", "number": 5, "outcome": "reproduced",
        "comment": "Reproduced.\u{200B}", "url": "https://evil.test/x", "editable": true,
        "slot": "repro_\u{200B}issue",
    });
    let mut after = serde_json::to_value(wire_item(&card)).unwrap();
    let verdict = after.as_object_mut().unwrap().remove("verdict").unwrap();
    assert_eq!(after, before);
    assert_eq!(verdict["comment"], "Reproduced.");
    assert_eq!(verdict["slot"], "repro_issue");
    assert_eq!(verdict["number"], 5);
    assert!(verdict.get("url").is_none());
}
