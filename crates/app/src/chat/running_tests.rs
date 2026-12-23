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

fn item(kind: ItemKind, seconds: f64) -> ChatItem {
    ChatItem {
        id: format!("i{seconds}"),
        kind,
        date: Some(seconds),
    }
}

fn ended() -> ItemKind {
    ItemKind::TurnEnd {
        seconds: 3.0,
        model: None,
    }
}

fn after(kinds: Vec<ItemKind>) -> Conversation {
    Conversation {
        items: kinds.into_iter().map(|kind| item(kind, 900.0)).collect(),
        ..Conversation::default()
    }
}

fn ended_at(seconds: f64) -> Conversation {
    Conversation {
        items: vec![item(ended(), seconds)],
        ..Conversation::default()
    }
}

fn seen(rows: &[OutboxRow], conversation: &Conversation) -> Option<String> {
    command(rows, conversation, false, SENT_MS + 5_000).map(|running| running.row)
}

fn shown(rows: &[OutboxRow]) -> Vec<Bubble> {
    rows.iter().map(bubble).collect()
}

#[test]
fn a_sent_command_the_transcript_does_not_have_yet_is_running() {
    for state in ["sending", "unsure"] {
        let rows = [row("o1", state, "! sleep 600", Some(SENT_MS))];
        let running = command(&rows, &ended_at(900.0), false, SENT_MS + 5_000).expect(state);
        assert_eq!(running.command, "sleep 600");
        assert_eq!(running.since_ms, SENT_MS);
        assert!(seen(&rows, &Conversation::default()).is_some());
    }
}

#[test]
fn a_command_is_not_running_once_the_transcript_went_on() {
    let rows = [row("o1", "unsure", "!sleep 600", Some(SENT_MS))];
    assert_eq!(seen(&rows, &ended_at(1_001.0)), None);
}

#[test]
fn a_plain_message_and_a_command_that_still_waits_are_not_running() {
    let rows = [
        row("o1", "unsure", "run the suite", Some(SENT_MS)),
        row("o2", "queued", "!ls", None),
        row("o3", "waiting", "!ls", Some(SENT_MS)),
    ];
    assert_eq!(seen(&rows, &ended_at(900.0)), None);
}

#[test]
fn the_running_command_offers_only_a_stop_and_the_rest_wait_for_it() {
    let rows = [
        row("o1", "unsure", "!sleep 600", Some(SENT_MS)),
        row("o2", "queued", "! sleep 600", None),
        row("o3", "queued", "and then push", None),
        row("o4", "box", "half typed", None),
    ];
    let running = command(&rows, &ended_at(900.0), false, SENT_MS + 5_000);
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

#[test]
fn a_command_typed_during_a_turn_is_not_running_yet() {
    let rows = [row("o1", "sending", "!ls", Some(SENT_MS))];
    let said = || ItemKind::Assistant {
        text: "Looking".into(),
    };
    for open in [
        vec![ItemKind::user("fix it")],
        vec![ItemKind::user("/review")],
        vec![ItemKind::user("fix it"), said()],
        vec![ItemKind::Tools(Vec::new())],
    ] {
        assert_eq!(seen(&rows, &after(open)), None);
    }
    let away = ItemKind::notice("You were away", "clock");
    let stopped = ItemKind::notice("Interrupted", "stop.circle");
    let output = ItemKind::CommandOutput { text: "ok".into() };
    for over in [
        vec![said(), ended(), away],
        vec![ItemKind::user("fix it"), stopped],
        vec![ItemKind::user("! ls"), output],
        vec![ItemKind::user("! true")],
        vec![ItemKind::user("/clear")],
    ] {
        assert!(seen(&rows, &after(over)).is_some());
    }
}

#[test]
fn the_first_command_runs_and_the_one_typed_after_it_waits() {
    let rows = [
        row("o1", "unsure", "!sleep 600", Some(SENT_MS)),
        row("o2", "sending", "!cargo test", Some(SENT_MS + 3_000)),
    ];
    assert_eq!(seen(&rows, &ended_at(900.0)).as_deref(), Some("o1"));
}

#[test]
fn a_command_the_session_holds_is_running_once_the_turn_is_over() {
    let rows = [
        row("o1", "in_queue", "!sleep 600", Some(SENT_MS)),
        row("o2", "queued", "and then push", None),
    ];
    let running = command(&rows, &ended_at(900.0), true, SENT_MS + 125_000).expect("it runs");
    assert_eq!((running.row.as_str(), running.since_ms), ("o1", SENT_MS));
    let mut bubbles = shown(&rows);
    explain(&mut bubbles, Some(&running));
    assert_eq!(bubbles[0].buttons, vec![Button::StopCommand]);
    assert_eq!(bubbles[1].status, Status::Busy(Busy::Command));

    let open = after(vec![ItemKind::user("fix it")]);
    assert_eq!(seen(&rows, &open), None, "it waits for the turn to end");
    let words = [row("o1", "in_queue", "run the suite", Some(SENT_MS))];
    assert_eq!(seen(&words, &ended_at(900.0)), None);
}

#[test]
fn a_command_that_was_lost_gives_way_to_the_next_one() {
    let rows = [
        row("o1", "unsure", "!sleep 600", Some(SENT_MS)),
        row("o2", "sending", "!cargo test", Some(SENT_MS + 300_000)),
    ];
    let now = SENT_MS + 301_000;
    let running = command(&rows, &ended_at(900.0), false, now);
    assert_eq!(running.map(|r| r.row).as_deref(), Some("o2"));
}

#[test]
fn beside_background_work_a_command_runs_no_longer_than_claude_code_lets_it() {
    let rows = [row("o1", "unsure", "!sleep 600", Some(SENT_MS))];
    let at = |ms: i64, at_prompt| command(&rows, &ended_at(900.0), at_prompt, SENT_MS + ms);
    assert!(at(119_000, true).is_some());
    assert_eq!(at(131_000, true), None);
    assert!(at(131_000, false).is_some());
}
