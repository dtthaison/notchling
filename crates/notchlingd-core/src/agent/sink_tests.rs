use super::*;
use crate::acting_ops_tests::FakeRoom;

fn rig() -> (Arc<FakeRoom>, AgentSink) {
    let room = Arc::new(FakeRoom::default());
    (room.clone(), AgentSink::new(room))
}

#[test]
fn a_change_is_published_as_session_changed_with_the_row_id() {
    let (room, sink) = rig();
    sink.changed("s1", Change::Started);
    sink.changed(
        "s1",
        Change::TurnEnded {
            stop: Some("end_turn".into()),
            error: None,
        },
    );
    sink.changed("s1", Change::Closed);
    let events = room.named(topics::SESSION_CHANGED);
    let words: Vec<&str> = events
        .iter()
        .map(|e| e["change"].as_str().unwrap())
        .collect();
    assert_eq!(words, ["started", "turn_ended", "closed"]);
    assert_eq!(events[0]["id"], "notchling:s1");
    assert_eq!(events[0]["session"], "s1");
    assert_eq!(events[0]["row"], Value::Null);
    assert_eq!(events[1]["stop"], "end_turn");
    assert!(events[1].get("error").is_none());
}

#[test]
fn chunks_are_throttled_per_session_and_start_again_after_the_close() {
    let (room, sink) = rig();
    for _ in 0..50 {
        sink.changed("s1", Change::Chunk);
    }
    sink.changed("s2", Change::Chunk);
    assert_eq!(room.named(topics::SESSION_CHANGED).len(), 2);
    sink.changed("s1", Change::Closed);
    sink.changed("s1", Change::Chunk);
    assert_eq!(room.named(topics::SESSION_CHANGED).len(), 4);
}

#[test]
fn every_change_has_its_own_word() {
    let words: std::collections::HashSet<&str> = [
        Change::Started,
        Change::Working,
        Change::Chunk,
        Change::TurnEnded {
            stop: None,
            error: None,
        },
        Change::PermissionGone {
            rpc_id: "1".into(),
            outcome: "x".into(),
        },
        Change::Ask {
            rpc_id: "2".into(),
            question: "q".into(),
            options: Vec::new(),
        },
        Change::AskGone {
            rpc_id: "2".into(),
            answered: true,
        },
        Change::Config,
        Change::Closed,
        Change::Compacting,
        Change::Compacted {
            stop: None,
            compacted: None,
            error: None,
            reason: None,
        },
    ]
    .iter()
    .map(word)
    .collect();
    assert_eq!(words.len(), 10);
}

#[test]
fn a_compaction_is_published_as_one_and_not_as_a_finished_turn() {
    let (room, sink) = rig();
    sink.changed(
        "s1",
        Change::Compacted {
            stop: None,
            compacted: None,
            error: None,
            reason: None,
        },
    );
    sink.changed(
        "s1",
        Change::Compacted {
            stop: None,
            compacted: None,
            error: Some("no summary".into()),
            reason: None,
        },
    );
    let events = room.named(topics::SESSION_CHANGED);
    assert_eq!(events[0]["change"], "compacted");
    assert!(events[0].get("error").is_none());
    assert!(events[0].get("stop").is_none());
    assert!(events[0].get("compacted").is_none());
    assert_eq!(events[1]["change"], "compacted");
    assert_eq!(events[1]["error"], "no summary");
}

#[test]
fn a_start_or_a_config_change_reports_the_options_seen() {
    let (room, sink) = rig();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let into = seen.clone();
    sink.on_options(Arc::new(move |session: &str| {
        into.lock().unwrap().push(session.to_string());
    }));
    sink.changed("s1", Change::Started);
    sink.changed("s1", Change::Working);
    sink.changed("s1", Change::Chunk);
    sink.changed("s2", Change::Working);
    sink.changed("s2", Change::Config);
    sink.changed("s2", Change::Closed);
    assert_eq!(*seen.lock().unwrap(), ["s1", "s2"]);
    assert_eq!(room.named(topics::SESSION_CHANGED).len(), 6);
}

#[test]
fn a_config_change_without_a_catalog_is_still_published() {
    let (room, sink) = rig();
    sink.changed("s1", Change::Config);
    let events = room.named(topics::SESSION_CHANGED);
    assert_eq!(events[0]["change"], "config");
}
