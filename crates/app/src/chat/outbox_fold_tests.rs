use super::outbox::{hidden_by_bubbles, OutboxFeed, Status};
use super::outgoing::Outgoing;
use notchling_engine::sessions::{Agent, AgentGroup, AgentTarget};
use notchling_engine::transcript::model::{ChatItem, Conversation, ItemKind};
use notchling_local_api::Event;
use serde_json::{json, Value};

const SESSION: &str = "ab12cd34";
const QUEUED_MS: i64 = 10_000;
const SENT_MS: i64 = 12_000;

const ONE_PICTURE: &str = "where add assets\n\n'/Users/me/Library/Application Support/Notch/drops/1795062208712/Shot 2026-11-19 at 11.23.40\u{202f}AM.png'";

fn event(name: &str, data: Value) -> Event {
    Event {
        event: name.into(),
        data,
    }
}

fn agent() -> Agent {
    Agent {
        id: "6f1c2a9e-3b7d-4e21-9a0c-5d8e7f6a1b2c".into(),
        name: "main".into(),
        project: "p".into(),
        cwd: "/w/p".into(),
        group: AgentGroup::Working,
        label: "Working".into(),
        detail: None,
        since_ms: 1,
        target: AgentTarget::Job(SESSION.into()),
        suggested_reply: None,
        transcript_path: None,
        host: "Background".into(),
        headless: false,
        config_dir: None,
        command: None,
        resume_session_id: None,
        at_prompt: false,
        node: None,
        worktree_path: None,
    }
}

fn wire(state: &str, text: &str) -> Value {
    json!({
        "id": "o1", "session": SESSION, "tool": "claude", "kind": "prompt", "text": text,
        "state": state, "position": 1, "queuedMs": QUEUED_MS, "updatedMs": QUEUED_MS,
        "via": "chat",
    })
}

fn queued(entries: &[&str]) -> Conversation {
    Conversation {
        queued: entries.iter().map(|e| (*e).to_owned()).collect(),
        ..Conversation::default()
    }
}

fn with_turn(text: &str, at: f64) -> Conversation {
    Conversation {
        items: vec![ChatItem {
            id: "u0".into(),
            kind: ItemKind::User {
                text: text.to_owned(),
                images: 0,
                merged: false,
            },
            date: Some(at),
        }],
        ..Conversation::default()
    }
}

fn feed_with(state: &str, text: &str) -> OutboxFeed {
    let mut feed = OutboxFeed::default();
    feed.seed(&[wire(state, text)]);
    feed
}

fn sent_feed(text: &str) -> OutboxFeed {
    let mut feed = OutboxFeed::default();
    feed.apply(
        &event("outbox.changed", json!({"row": wire("sending", text)})),
        QUEUED_MS,
    );
    feed.apply(
        &event(
            "outbox.removed",
            json!({"id": "o1", "session": SESSION, "why": "sent"}),
        ),
        SENT_MS,
    );
    feed
}

#[test]
fn a_sent_message_swallows_the_queue_entry_that_names_it() {
    let feed = sent_feed("fix the build");
    let conversation = queued(&["fix the build"]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    assert_eq!(bubbles.len(), 1);
    assert_eq!(bubbles[0].status, Status::Sent);
    assert_eq!(hidden_by_bubbles(&conversation.queued, &bubbles), vec![0]);
}

#[test]
fn a_sent_message_swallows_its_entry_whatever_the_spacing() {
    let feed = sent_feed("fix  the build\n");
    let conversation = queued(&["other", " fix the build "]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    assert_eq!(hidden_by_bubbles(&conversation.queued, &bubbles), vec![1]);
}

#[test]
fn a_message_being_sent_becomes_the_queued_one_in_place() {
    let feed = feed_with("sending", "fix the build");
    let conversation = queued(&["fix the build"]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    assert_eq!(bubbles.len(), 1);
    assert!(
        matches!(bubbles[0].status, Status::QueuedInSession(_)),
        "{:?}",
        bubbles[0].status
    );
    assert_eq!(bubbles[0].id, "o1");
    assert_eq!(hidden_by_bubbles(&conversation.queued, &bubbles), vec![0]);
}

#[test]
fn a_message_being_sent_stays_sending_while_the_queue_does_not_name_it() {
    let feed = feed_with("sending", "fix the build");
    let bubbles = feed.bubbles_for_in(&agent(), &queued(&["something else"]));
    assert_eq!(bubbles[0].status, Status::Sending);
}

#[test]
fn a_picture_message_in_the_sending_state_does_not_show_twice() {
    let feed = feed_with("sending", ONE_PICTURE);
    let conversation = queued(&["[Image #4]where add assets"]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    assert_eq!(bubbles.len(), 1);
    assert_eq!(hidden_by_bubbles(&conversation.queued, &bubbles), vec![0]);
}

#[test]
fn two_equal_messages_hide_one_entry_each() {
    let feed = sent_feed("ok");
    let conversation = queued(&["ok", "ok"]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    assert_eq!(hidden_by_bubbles(&conversation.queued, &bubbles), vec![0]);
}

#[test]
fn a_chip_in_front_of_the_words_is_not_a_different_message() {
    let before = Conversation::default();
    let out = Outgoing::new("where add assets", &before, 10_000);
    assert!(out.arrived(&queued(&["[Image #4]where add assets"])));
    assert!(!out.arrived(&queued(&["[Image #4]where add asset"])));
}

#[test]
fn a_sent_bubble_goes_in_the_frame_its_turn_arrives() {
    let feed = sent_feed("fix the build");
    let shown = feed.bubbles_for_in(&agent(), &with_turn("fix the build", 13.0));
    assert!(shown.is_empty(), "{shown:?}");
}
