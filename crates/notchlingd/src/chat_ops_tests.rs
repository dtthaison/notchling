use crate::acting_ops_tests::FakeRoom;
use crate::chat_ops::ChatOps;
use crate::consent_testkit::agent_caller;
use crate::limits_ops_tests::TempDir;
use crate::op_group::OpGroup;
use notchling_local_api::ErrorCode;
use notchling_local_api::{ops, topics, OpSpec, Tier};
use serde_json::json;
use std::sync::Arc;

fn ops_with_room() -> (ChatOps, Arc<FakeRoom>) {
    let room = Arc::new(FakeRoom::default());
    (ChatOps::new(room.clone()), room)
}

fn attach_app(room: &FakeRoom) {
    room.app.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut following = room.following.lock().unwrap();
    following.push(topics::CHAT.to_owned());
}

fn file() -> TempDir {
    let dir = TempDir::new("chat-ops");
    dir.write("order.rb", "puts 1\n");
    dir
}

#[test]
fn an_existing_file_is_published_to_the_app() {
    let (ops, room) = ops_with_room();
    let dir = file();
    let path = dir.path("order.rb");
    let reply = ops
        .call(
            &agent_caller(),
            ops::CHAT_OPEN_FILE,
            &json!({"path": path, "session": "s1"}),
        )
        .unwrap();
    assert_eq!(reply["ok"], json!(true));
    let events = room.events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, topics::CHAT_OPEN_FILE);
    assert_eq!(events[0].1["session"], json!("s1"));
}

#[test]
fn a_missing_file_a_folder_and_a_relative_path_are_refused() {
    let (ops, room) = ops_with_room();
    let dir = file();
    for path in [
        json!("/nonexistent/nl/none.rb"),
        json!(dir.root()),
        json!("order.rb"),
        json!(7),
    ] {
        let error = ops
            .call(&agent_caller(), ops::CHAT_OPEN_FILE, &json!({"path": path}))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::BadRequest);
    }
    assert!(room.events.lock().unwrap().is_empty());
}

#[test]
fn the_op_acts_and_the_topic_is_for_the_app() {
    let (ops, _) = ops_with_room();
    assert_eq!(ops.spec(ops::CHAT_OPEN_FILE), Some(OpSpec::AGENT_ACTS));
    assert_eq!(ops.spec(ops::SHELLS_STOP), None);
    assert_eq!(ops.topic_tier(topics::CHAT), Some(Tier::App));
}

#[test]
fn a_call_forwarded_from_another_node_is_refused() {
    let (ops, room) = ops_with_room();
    let mut caller = agent_caller();
    caller.client = notchling_local_api::ClientKind::Node;
    let dir = file();
    let error = ops
        .call(
            &caller,
            ops::CHAT_OPEN_FILE,
            &json!({"path": dir.path("order.rb")}),
        )
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Forbidden);
    assert!(room.events.lock().unwrap().is_empty());
}

#[test]
fn settings_open_publishes_a_known_key_and_refuses_others() {
    let (ops, room) = ops_with_room();
    assert_eq!(ops.spec(ops::SETTINGS_OPEN), Some(OpSpec::AGENT_ACTS));
    let reply = ops
        .call(
            &agent_caller(),
            ops::SETTINGS_OPEN,
            &json!({"key": "showPet"}),
        )
        .unwrap();
    assert_eq!(reply["key"], json!("showPet"));
    {
        let events = room.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, topics::SETTINGS_OPEN);
        assert_eq!(events[0].1["key"], json!("showPet"));
    }
    for args in [
        json!({"key": "noSuchSetting"}),
        json!({"key": "chatWindowFrame"}),
        json!({}),
        json!({"key": 7}),
    ] {
        let error = ops
            .call(&agent_caller(), ops::SETTINGS_OPEN, &args)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::BadRequest);
    }
    assert_eq!(room.events.lock().unwrap().len(), 1);
    let reply = ops
        .call(
            &agent_caller(),
            ops::SETTINGS_OPEN,
            &json!({"key": "semanticPaused"}),
        )
        .unwrap();
    assert_eq!(reply["page"], json!("search"));
}

#[test]
fn inbox_open_only_asks_this_macs_app_to_show_the_inbox() {
    let (ops, room) = ops_with_room();
    assert_eq!(ops.spec(ops::INBOX_OPEN), Some(OpSpec::AGENT_ACTS));
    let mut far = agent_caller();
    far.client = notchling_local_api::ClientKind::Node;
    let error = ops.call(&far, ops::INBOX_OPEN, &json!({})).unwrap_err();
    assert_eq!(error.code, ErrorCode::Forbidden);
    assert!(room.events.lock().unwrap().is_empty());
    attach_app(&room);
    let reply = ops
        .call(&agent_caller(), ops::INBOX_OPEN, &json!({"id": "any"}))
        .unwrap();
    assert_eq!(reply, json!({"ok": true}));
    let events = room.events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, topics::INBOX_OPEN);
    assert_eq!(events[0].1, json!({}), "nothing else reaches the app");
}

#[cfg(unix)]
#[test]
fn a_link_is_followed_to_its_file_and_a_pipe_or_device_is_refused() {
    let (ops, room) = ops_with_room();
    let dir = file();
    let real = dir.path("order.rb");
    let link = dir.path("link.rb");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let reply = ops
        .call(&agent_caller(), ops::CHAT_OPEN_FILE, &json!({"path": link}))
        .unwrap();
    let shown = std::fs::canonicalize(&real).unwrap();
    assert_eq!(reply["path"], json!(shown));
    assert_eq!(room.events.lock().unwrap()[0].1["path"], json!(shown));
    let pipe = dir.path("pipe.rb");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.is_ok_and(|m| m.success()));
    for path in [pipe, "/dev/null".into()] {
        let error = ops
            .call(&agent_caller(), ops::CHAT_OPEN_FILE, &json!({"path": path}))
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::BadRequest);
    }
}

#[test]
fn a_reply_says_when_no_app_is_there_to_show_it() {
    let dir = file();
    let asked = [
        (ops::CHAT_OPEN_FILE, json!({"path": dir.path("order.rb")})),
        (ops::SETTINGS_OPEN, json!({"key": "searchShortcut"})),
        (ops::INBOX_OPEN, json!({})),
    ];
    let (ops, room) = ops_with_room();
    for (op, args) in &asked {
        let reply = ops.call(&agent_caller(), op, args).unwrap();
        assert_eq!(reply["shown"], json!(false), "{op}");
    }
    attach_app(&room);
    for (op, args) in &asked {
        let reply = ops.call(&agent_caller(), op, args).unwrap();
        assert_eq!(reply.get("shown"), None, "{op}");
    }
}
