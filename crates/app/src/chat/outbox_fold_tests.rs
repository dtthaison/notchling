use super::outbox::{hidden_by_bubbles, hidden_queued, unbubbled_entries, OutboxFeed, Status};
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
        blocker: None,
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
fn a_local_message_tied_to_a_row_gives_way_to_that_row_whatever_its_words() {
    let feed = feed_with("sending", ONE_PICTURE);
    let bubbles = feed.bubbles_for_in(&agent(), &Conversation::default());
    let entries = vec![
        ("where add".to_owned(), Some("o1".to_owned())),
        ("other".to_owned(), Some("o2".to_owned())),
    ];
    let kept = unbubbled_entries(entries, &bubbles);
    assert_eq!(kept, vec![("other".to_owned(), Some("o2".to_owned()))]);
}

fn two_rows(first: (&str, &str, &str), second: (&str, &str, &str)) -> OutboxFeed {
    let mut feed = OutboxFeed::default();
    let one = |(id, state, text): (&str, &str, &str), at: i64| {
        let mut row = wire(state, text);
        row["id"] = json!(id);
        row["queuedMs"] = json!(at);
        row["position"] = json!(at);
        row
    };
    feed.seed(&[one(first, QUEUED_MS), one(second, QUEUED_MS + 1)]);
    feed
}

#[test]
fn an_unsure_message_keeps_its_status_and_buttons() {
    let feed = feed_with("unsure", "ok");
    let bubbles = feed.bubbles_for_in(&agent(), &queued(&["ok"]));
    assert_eq!(bubbles[0].status, Status::MayBeIn);
    assert!(!bubbles[0].buttons.is_empty());
}

#[test]
fn an_unsure_message_does_not_take_the_entry_of_a_queued_one() {
    let feed = two_rows(("o1", "unsure", "ok"), ("o2", "in_queue", "ok"));
    let conversation = queued(&["ok"]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    assert_eq!(bubbles[0].status, Status::MayBeIn);
    assert!(matches!(bubbles[1].status, Status::QueuedInSession(_)));
    assert_eq!(hidden_by_bubbles(&conversation.queued, &bubbles), vec![0]);
}

#[test]
fn a_pending_row_claims_the_entry_before_a_sent_bubble() {
    let mut feed = sent_feed("ok");
    let mut row = wire("sending", "ok");
    row["id"] = json!("o2");
    row["queuedMs"] = json!(SENT_MS + 1);
    feed.seed(&[row]);
    let conversation = queued(&["ok"]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    let sending = bubbles.iter().find(|b| b.id == "o2").expect("the row");
    assert!(
        matches!(sending.status, Status::QueuedInSession(_)),
        "{:?}",
        sending.status
    );
}

#[test]
fn a_sent_bubble_does_not_hide_an_entry_a_pending_row_holds() {
    let mut feed = sent_feed("ok");
    let mut row = wire("in_queue", "ok");
    row["id"] = json!("o2");
    row["queuedMs"] = json!(SENT_MS + 1);
    feed.seed(&[row]);
    let conversation = queued(&["ok", "ok"]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    assert_eq!(bubbles.len(), 2);
    assert_eq!(
        hidden_by_bubbles(&conversation.queued, &bubbles).len(),
        2,
        "each bubble hides its own entry"
    );
    let one_entry = queued(&["ok"]);
    let bubbles = feed.bubbles_for_in(&agent(), &one_entry);
    assert_eq!(hidden_by_bubbles(&one_entry.queued, &bubbles).len(), 1);
    assert!(matches!(
        bubbles.iter().find(|b| b.id == "o2").unwrap().status,
        Status::QueuedInSession(_)
    ));
}

#[test]
fn an_old_sent_bubble_no_longer_hides_an_entry() {
    let feed = sent_feed("ok");
    let conversation = queued(&["ok"]);
    let late = SENT_MS + super::outgoing::GRACE_MS;
    let bubbles = feed.bubbles_for_in_at(&agent(), &conversation, late);
    assert!(bubbles.is_empty(), "{bubbles:?}");
    let soon = feed.bubbles_for_in_at(&agent(), &conversation, SENT_MS + 1_000);
    assert_eq!(hidden_by_bubbles(&conversation.queued, &soon), vec![0]);
}

#[test]
fn a_bubble_taken_by_id_is_not_taken_again_by_words() {
    let feed = feed_with("sending", "ok");
    let bubbles = feed.bubbles_for_in(&agent(), &Conversation::default());
    let entries = vec![
        ("ok".to_owned(), Some("o1".to_owned())),
        ("ok".to_owned(), None),
    ];
    let kept = unbubbled_entries(entries, &bubbles);
    assert_eq!(kept, vec![("ok".to_owned(), None)]);
}

#[test]
fn an_unboxed_message_before_a_boxed_one_is_not_taken_by_its_bubble() {
    let feed = feed_with("sending", "ok");
    let bubbles = feed.bubbles_for_in(&agent(), &Conversation::default());
    let entries = vec![
        ("ok".to_owned(), None),
        ("ok".to_owned(), Some("o1".to_owned())),
    ];
    let kept = unbubbled_entries(entries, &bubbles);
    assert_eq!(kept, vec![("ok".to_owned(), None)]);
}

#[test]
fn an_expired_sent_bubble_does_not_eat_the_turn_of_a_newer_equal_row() {
    let mut feed = sent_feed("ok");
    let mut row = wire("sending", "ok");
    row["id"] = json!("o2");
    row["queuedMs"] = json!(SENT_MS + 1);
    feed.seed(&[row]);
    let turn = Conversation {
        items: vec![ChatItem {
            id: "u0".into(),
            kind: ItemKind::User {
                text: "ok".to_owned(),
                images: 0,
                merged: false,
                pastes: Vec::new(),
            },
            date: Some(13.0),
        }],
        ..Conversation::default()
    };
    let late = SENT_MS + super::outgoing::GRACE_MS;
    let bubbles = feed.bubbles_for_in_at(&agent(), &turn, late);
    assert!(bubbles.is_empty(), "{bubbles:?}");
}

#[test]
fn a_queued_shell_command_shows_once_though_claude_code_drops_the_bang() {
    let feed = feed_with("in_queue", "! /opt/x --y");
    let conversation = queued(&["/opt/x --y"]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    assert_eq!(bubbles.len(), 1);
    assert!(matches!(bubbles[0].status, Status::QueuedInSession(_)));
    assert_eq!(hidden_by_bubbles(&conversation.queued, &bubbles), vec![0]);
    let rows = feed.rows(SESSION);
    assert_eq!(hidden_queued(&conversation.queued, rows), Some(0));
}

#[test]
fn a_sent_shell_command_swallows_its_entry_without_the_bang() {
    let feed = sent_feed("!/opt/x  --y");
    let conversation = queued(&["/opt/x --y"]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    assert_eq!(hidden_by_bubbles(&conversation.queued, &bubbles), vec![0]);
}

#[test]
fn a_plain_row_does_not_take_an_entry_that_adds_a_bang_or_drops_words() {
    let feed = feed_with("in_queue", "/opt/x --y");
    let conversation = queued(&["! /opt/x --y", "/opt/x"]);
    let bubbles = feed.bubbles_for_in(&agent(), &conversation);
    assert!(hidden_by_bubbles(&conversation.queued, &bubbles).is_empty());
}
