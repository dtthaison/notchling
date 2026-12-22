use super::connection::Connection;
use super::test_support::{data, error_code, is_ok, RecordingIo, Rig};
use serde_json::{json, Value};
use std::sync::Arc;

fn ask(rig: &Rig, connection: &Arc<Connection>, io: &RecordingIo, body: Value) -> Value {
    rig.send(connection, &body.to_string());
    io.last_json()
}

fn calls(rig: &Rig) -> Vec<(String, Value)> {
    rig.backend.with(|s| s.work_calls.clone())
}

fn answered(rig: &Rig, op: &str, reply: Value) {
    rig.backend
        .with(|s| s.work_replies.insert(op.to_string(), reply));
}

#[test]
fn reads_pass_only_the_known_arguments() {
    let rig = Rig::new();
    answered(&rig, "work.list", json!({"items": []}));
    let (connection, io, _) = rig.login("phone");
    let reply = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 2, "op": "work.list", "project": "notchling", "states": ["review", 4], "limit": 20, "extra": "x"}),
    );
    assert!(is_ok(&reply), "{reply}");
    assert_eq!(data(&reply), json!({"items": []}));
    assert_eq!(
        calls(&rig),
        vec![(
            "work.list".to_string(),
            json!({"project": "notchling", "states": ["review"], "limit": 20})
        )]
    );
}

#[test]
fn a_read_names_what_it_needs() {
    let rig = Rig::new();
    answered(&rig, "work.get", json!({}));
    answered(&rig, "output.get", json!({}));
    answered(&rig, "work.proof", json!({}));
    let (connection, io, _) = rig.login("phone");
    for (id, op) in [(2, "work.get"), (3, "output.get"), (4, "work.proof")] {
        let reply = ask(&rig, &connection, &io, json!({"id": id, "op": op}));
        assert_eq!(error_code(&reply), Some("invalid"), "{reply}");
    }
    assert!(calls(&rig).is_empty());
}

#[test]
fn an_older_mac_answers_invalid() {
    let rig = Rig::new();
    let (connection, io, _) = rig.login("phone");
    for (id, op) in [(2, "work.list"), (3, "work.outputs"), (4, "work.proof")] {
        let reply = ask(&rig, &connection, &io, json!({"id": id, "op": op}));
        assert_eq!(error_code(&reply), Some("invalid"), "{reply}");
    }
}

#[test]
fn steer_and_decide_need_acting_and_stop_does_not() {
    let rig = Rig::new();
    answered(&rig, "work.stop", json!({"stopped": 1}));
    rig.backend.with(|s| s.acting_off = true);
    let (connection, io, _) = rig.login("phone");
    for (id, body) in [
        (
            2,
            json!({"op": "work.steer", "itemId": "wi-1", "text": "go slow"}),
        ),
        (
            3,
            json!({"op": "work.decide", "itemId": "wi-1", "action": "approve"}),
        ),
    ] {
        let mut body = body;
        body["id"] = json!(id);
        let reply = ask(&rig, &connection, &io, body);
        assert_eq!(error_code(&reply), Some("invalid"), "{reply}");
    }
    assert!(calls(&rig).is_empty());
    let reply = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 4, "op": "work.stop", "itemId": "wi-1"}),
    );
    assert!(is_ok(&reply), "{reply}");
    assert_eq!(calls(&rig).len(), 1);
}

#[test]
fn decide_checks_the_action_and_audits_by_action_without_text() {
    let rig = Rig::new();
    answered(&rig, "work.decide", json!({"state": "queued"}));
    answered(&rig, "work.steer", json!({"noted": true, "n": 2}));
    let (connection, io, _) = rig.login("phone");
    let bad = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 2, "op": "work.decide", "itemId": "wi-1", "action": "delete"}),
    );
    assert_eq!(error_code(&bad), Some("invalid"), "{bad}");
    let good = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 3, "op": "work.decide", "itemId": "wi-1", "action": "approve", "key": "k1"}),
    );
    assert!(is_ok(&good), "{good}");
    let steered = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 4, "op": "work.steer", "itemId": "wi-1", "text": "secret words", "forBot": "next", "key": "k2"}),
    );
    assert!(is_ok(&steered), "{steered}");
    assert_eq!(
        calls(&rig)[1].1,
        json!({"key": "k2", "itemId": "wi-1", "text": "secret words", "forBot": "next"})
    );
    let audit = rig.audit.recent();
    let ops: Vec<&str> = audit.iter().map(|e| e.op.as_str()).collect();
    assert!(ops.contains(&"work.decide:approve"), "{ops:?}");
    assert!(ops.contains(&"work.steer"), "{ops:?}");
    assert!(audit
        .iter()
        .all(|e| !format!("{e:?}").contains("secret words")));
}

#[test]
fn rereview_reject_passes_the_authenticated_device_to_the_backend() {
    let rig = Rig::new();
    answered(&rig, "work.decide", json!({"state": "closed"}));
    let (connection, io, _) = rig.login("phone");
    let reply = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 2, "op": "work.decide", "itemId": "wi-1", "action": "reject", "device": "untrusted"}),
    );
    assert!(is_ok(&reply), "{reply}");
    assert_eq!(calls(&rig)[0].1["device"], connection.device_id());
}

#[test]
fn a_long_note_or_key_is_refused() {
    let rig = Rig::new();
    answered(&rig, "work.steer", json!({"noted": true}));
    let (connection, io, _) = rig.login("phone");
    let long = "a".repeat(2001);
    let reply = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 2, "op": "work.steer", "itemId": "wi-1", "text": long}),
    );
    assert_eq!(error_code(&reply), Some("invalid"), "{reply}");
    let key = "k".repeat(129);
    let reply = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 3, "op": "work.steer", "itemId": "wi-1", "text": "ok", "key": key}),
    );
    assert_eq!(error_code(&reply), Some("invalid"), "{reply}");
    assert!(calls(&rig).is_empty());
}

#[test]
fn stop_needs_a_target() {
    let rig = Rig::new();
    answered(&rig, "work.stop", json!({"stopped": 0}));
    let (connection, io, _) = rig.login("phone");
    let reply = ask(&rig, &connection, &io, json!({"id": 2, "op": "work.stop"}));
    assert_eq!(error_code(&reply), Some("invalid"), "{reply}");
    let reply = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 3, "op": "work.stop", "all": true}),
    );
    assert!(is_ok(&reply), "{reply}");
}

#[test]
fn a_message_naming_bot_media_gets_its_media_refs_and_keeps_its_text() {
    let rig = Rig::new();
    answered(
        &rig,
        "media.list",
        json!({"items": [{"id": "m1", "kind": "image", "mime": "image/png", "size": 10, "name": "a.png", "aiGenerated": true}]}),
    );
    let text = format!(
        "look {} {}",
        notchling_engine::bots::personal::media_text::marker("assistant", "m1"),
        notchling_engine::bots::personal::media_text::marker("assistant", "gone")
    );
    let mut answer = json!({"messages": [{"id": "x", "text": text}, {"id": "y", "text": "plain"}], "hasMore": false});
    rig.router.fill_media(&mut answer);
    assert_eq!(
        answer["messages"][0]["media"],
        json!([{"id": "m1", "kind": "image", "mime": "image/png", "size": 10, "name": "a.png", "aiGenerated": true, "bot": "assistant"}])
    );
    assert_eq!(answer["messages"][0]["text"], text);
    assert!(answer["messages"][1].get("media").is_none());
    assert_eq!(calls(&rig).len(), 1);
}

#[test]
fn verdict_edit_needs_a_login_passes_item_and_text_and_audits_without_text() {
    let rig = Rig::new();
    answered(&rig, "bots.verdictEdit", json!({"ok": true}));
    let (stranger, stranger_io) = rig.connect("192.168.1.99");
    let refused = ask(
        &rig,
        &stranger,
        &stranger_io,
        json!({"id": 1, "op": "bots.verdictEdit", "itemId": "verify-post:o/r#5:1", "text": "x"}),
    );
    assert!(!is_ok(&refused), "{refused}");
    assert!(calls(&rig).is_empty());
    let (connection, io, _) = rig.login("phone");
    let empty = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 2, "op": "bots.verdictEdit", "itemId": "verify-post:o/r#5:1", "text": "  "}),
    );
    assert_eq!(error_code(&empty), Some("invalid"), "{empty}");
    let good = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 3, "op": "bots.verdictEdit", "itemId": "verify-post:o/r#5:1", "text": "secret words", "extra": 1}),
    );
    assert!(is_ok(&good), "{good}");
    assert_eq!(data(&good)["ok"], json!(true));
    assert_eq!(
        calls(&rig),
        vec![(
            "bots.verdictEdit".to_string(),
            json!({"itemId": "verify-post:o/r#5:1", "text": "secret words"})
        )]
    );
    let audit = rig.audit.recent();
    let ops: Vec<&str> = audit.iter().map(|e| e.op.as_str()).collect();
    assert!(ops.contains(&"bots.verdictEdit"), "{ops:?}");
    assert!(ops.contains(&"bots.verdictEdit:refused"), "{ops:?}");
    assert!(audit
        .iter()
        .all(|e| !format!("{e:?}").contains("secret words")));
}

#[test]
fn verdict_edit_needs_acting() {
    let rig = Rig::new();
    answered(&rig, "bots.verdictEdit", json!({"ok": true}));
    rig.backend.with(|s| s.acting_off = true);
    let (connection, io, _) = rig.login("phone");
    let reply = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 2, "op": "bots.verdictEdit", "itemId": "verify-post:o/r#5:1", "text": "x"}),
    );
    assert_eq!(error_code(&reply), Some("invalid"), "{reply}");
    assert!(calls(&rig).is_empty());
    rig.backend.with(|s| s.acting_off = false);
    let reply = ask(
        &rig,
        &connection,
        &io,
        json!({"id": 3, "op": "bots.verdictEdit", "itemId": "verify-post:o/r#5:1", "text": "x"}),
    );
    assert!(is_ok(&reply), "{reply}");
    assert_eq!(calls(&rig).len(), 1);
}
