use notchling_engine::transcript::model::{ChatItem, Conversation, ItemKind};
use serde_json::json;

use super::{command, explain};
use crate::chat::busy::Busy;
use crate::chat::outbox::{bubble, Bubble, Button, OutboxRow, Status};

const SENT_MS: i64 = 1_000_000;

fn row(id: &str, state: &str, text: &str, attempt_ms: Option<i64>) -> OutboxRow {
    let mut wire = json!({
        "id": id, "session": "ab12cd34", "tool": "claude", "kind": "prompt",
        "text": text, "state": state, "position": 1,
        "queuedMs": 1, "updatedMs": 1, "via": "chat",
    });
    if let Some(at) = attempt_ms {
        wire["attemptMs"] = json!(at);
    }
    OutboxRow::from_wire(&wire).expect("a row")
}

fn said_at(seconds: f64) -> Conversation {
    Conversation {
        items: vec![ChatItem {
            id: "i0".into(),
            kind: ItemKind::user("before"),
            date: Some(seconds),
        }],
        ..Conversation::default()
    }
}

fn shown(rows: &[OutboxRow]) -> Vec<Bubble> {
    rows.iter().map(bubble).collect()
}

#[test]
fn a_sent_command_the_transcript_does_not_have_yet_is_running() {
    for state in ["sending", "unsure"] {
        let rows = [row("o1", state, "! sleep 600", Some(SENT_MS))];
        let running = command(&rows, &said_at(900.0)).expect(state);
        assert_eq!(running.command, "sleep 600");
        assert_eq!(running.since_ms, SENT_MS);
        assert!(command(&rows, &Conversation::default()).is_some());
    }
}

#[test]
fn a_command_is_not_running_once_the_transcript_went_on() {
    let rows = [row("o1", "unsure", "!sleep 600", Some(SENT_MS))];
    assert_eq!(command(&rows, &said_at(1_001.0)), None);
}

#[test]
fn a_plain_message_and_a_command_that_still_waits_are_not_running() {
    let rows = [
        row("o1", "unsure", "run the suite", Some(SENT_MS)),
        row("o2", "queued", "!ls", None),
        row("o3", "waiting", "!ls", Some(SENT_MS)),
    ];
    assert_eq!(command(&rows, &said_at(900.0)), None);
}

#[test]
fn the_running_command_offers_only_a_stop_and_the_rest_wait_for_it() {
    let rows = [
        row("o1", "unsure", "!sleep 600", Some(SENT_MS)),
        row("o2", "queued", "! sleep 600", None),
        row("o3", "queued", "and then push", None),
        row("o4", "box", "half typed", None),
    ];
    let running = command(&rows, &said_at(900.0));
    let mut bubbles = shown(&rows);
    let boxed = bubbles[3].clone();
    explain(&mut bubbles, running.as_ref());
    let since_ms = SENT_MS;
    assert_eq!(bubbles[0].status, Status::Busy(Busy::Running { since_ms }));
    assert_eq!(bubbles[0].buttons, vec![Button::StopCommand]);
    assert_eq!(bubbles[1].status, Status::Busy(Busy::SameCommand));
    assert_eq!(bubbles[1].buttons, vec![Button::Edit, Button::Remove]);
    assert_eq!(bubbles[2].status, Status::Busy(Busy::Command));
    assert_eq!(bubbles[3], boxed);
}

#[test]
fn nothing_changes_while_no_command_runs() {
    let rows = [row("o1", "unsure", "!sleep 600", Some(SENT_MS))];
    let mut bubbles = shown(&rows);
    let before = bubbles.clone();
    explain(&mut bubbles, None);
    assert_eq!(bubbles, before);
}
