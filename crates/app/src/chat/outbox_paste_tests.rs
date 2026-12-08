use super::outbox::{OutboxFeed, OutboxRow};
use super::outgoing::{Outgoing, Turns, Wanted};
use crate::testutil::Scratch;
use notchling_engine::transcript::conversation;
use notchling_engine::transcript::model::Conversation;
use notchling_local_api::Event;
use serde_json::{json, Value};

const SESSION: &str = "ab12cd34";
const QUEUED_MS: i64 = 10_000;
const SENT_MS: i64 = 12_000;

fn body() -> String {
    (1..=19)
        .map(|n| format!("harbor line {n}: the blue lantern crosses the bridge"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn other_body() -> String {
    body().replace("line 7:", "line 7 changed:")
}

fn wrapped(words_before: &str, pasted: &str, words_after: &str) -> String {
    format!(
        "{words_before}\n\n<pasted_content id=\"c4f1\">\n{pasted}\n</pasted_content id=\"c4f1\">\n\n{words_after}"
    )
}

fn transcript(scratch: &Scratch, content: &str) -> Conversation {
    let line = json!({
        "type": "user",
        "uuid": "u-paste-1",
        "timestamp": "1970-01-01T00:00:12.500Z",
        "message": {"role": "user", "content": content},
    });
    let path = scratch.path().join("session.jsonl");
    std::fs::write(&path, format!("{line}\n")).expect("write the transcript");
    conversation::read(&path.to_string_lossy())
}

fn wire(state: &str, text: &str) -> Value {
    json!({
        "id": "o1", "session": SESSION, "tool": "claude", "kind": "prompt", "text": text,
        "state": state, "why": "not_found", "position": 1, "queuedMs": QUEUED_MS,
        "updatedMs": QUEUED_MS, "attemptMs": QUEUED_MS + 500, "via": "chat",
    })
}

fn event(name: &str, data: Value) -> Event {
    Event {
        event: name.into(),
        data,
    }
}

fn echo_cleared(sent: &str, conversation: &Conversation) -> bool {
    let mut feed = OutboxFeed::default();
    feed.apply(
        &event("outbox.changed", json!({"row": wire("sending", sent)})),
        QUEUED_MS,
    );
    feed.apply(
        &event(
            "outbox.removed",
            json!({"id": "o1", "session": SESSION, "why": "sent"}),
        ),
        SENT_MS,
    );
    assert_eq!(feed.bubbles(SESSION).len(), 1);
    feed.settle(SESSION, conversation, SENT_MS + 1_000);
    feed.bubbles(SESSION).is_empty()
}

#[test]
fn a_pasted_message_the_transcript_wraps_clears_its_sent_echo() {
    let scratch = Scratch::new("paste-echo");
    let sent = format!("please review this\n\n{}\n\nthanks", body());
    let shown = transcript(&scratch, &wrapped("please review this", &body(), "thanks"));
    assert!(echo_cleared(&sent, &shown));
}

#[test]
fn a_message_that_is_only_a_paste_clears_its_sent_echo() {
    let scratch = Scratch::new("paste-echo-only");
    let shown = transcript(&scratch, &wrapped("", &body(), ""));
    assert!(echo_cleared(&body(), &shown));
}

#[test]
fn a_pasted_message_arrives_and_is_taken_by_its_turn() {
    let scratch = Scratch::new("paste-arrives");
    let shown = transcript(&scratch, &wrapped("", &body(), ""));
    let out = Outgoing::new(&body(), &Conversation::default(), 0);
    assert!(out.arrived(&shown));
    assert!(Turns::new(&shown).take(&Wanted::of(&body()), 0.0));
}

#[test]
fn a_pasted_message_waits_for_the_turn_that_has_its_body() {
    let scratch = Scratch::new("paste-other");
    let sent = format!("please review this\n\n{}", body());
    let shown = transcript(&scratch, &wrapped("please review this", &other_body(), ""));
    assert!(!echo_cleared(&sent, &shown));
    assert!(!Outgoing::new(&sent, &Conversation::default(), 0).arrived(&shown));
}

#[test]
fn a_turn_with_only_the_words_around_a_paste_does_not_clear_the_echo() {
    let scratch = Scratch::new("paste-words");
    let sent = format!("please review this\n\n{}", body());
    let shown = transcript(&scratch, "please review this");
    assert!(!echo_cleared(&sent, &shown));
    let short = transcript(&scratch, &wrapped("", "harbor line 1", ""));
    assert!(!echo_cleared(&body(), &short));
}

#[test]
fn a_chip_the_transcript_keeps_as_text_clears_the_echo_for_the_same_words_and_size() {
    let scratch = Scratch::new("paste-chip");
    let sent = format!("please review this\n\n{}\n\nthanks", body());
    let shown = transcript(
        &scratch,
        "please review this [Pasted text #1 +18 lines] thanks",
    );
    assert!(echo_cleared(&sent, &shown));
}

#[test]
fn a_chip_beside_other_words_or_another_size_does_not_clear_the_echo() {
    let scratch = Scratch::new("paste-chip-no");
    let sent = format!("please review this\n\n{}\n\nthanks", body());
    let other_words = transcript(
        &scratch,
        "please ignore this [Pasted text #1 +18 lines] thanks",
    );
    assert!(!echo_cleared(&sent, &other_words));
    let other_size = transcript(
        &scratch,
        "please review this [Pasted text #1 +40 lines] thanks",
    );
    assert!(!echo_cleared(&sent, &other_size));
    let bare = transcript(&scratch, "[Pasted text #1 +18 lines]");
    assert!(!echo_cleared(&sent, &bare));
}

#[test]
fn a_queued_entry_with_the_paste_wrapped_hides_its_in_queue_row() {
    let row = OutboxRow::from_wire(&wire("in_queue", &body())).expect("a row");
    let queued = vec![wrapped("", &body(), "")];
    assert_eq!(super::outbox::hidden_queued(&queued, &[row]), Some(0));
}

#[test]
fn a_bare_chip_does_not_clear_an_echo_of_either_size() {
    let scratch = Scratch::new("paste-bare");
    let shown = transcript(&scratch, "[Pasted text #1 +18 lines]");
    let eighteen = body().lines().take(18).collect::<Vec<_>>().join("\n");
    assert!(!echo_cleared(&eighteen, &shown));
    assert!(!echo_cleared(&body(), &shown));
}

#[test]
fn a_chip_and_a_short_word_do_not_clear_an_echo_that_ends_in_it() {
    let scratch = Scratch::new("paste-short");
    let shown = transcript(&scratch, "[Pasted text #1 +18 lines] thanks");
    assert!(!echo_cleared(&format!("{}\n\nthanks", body()), &shown));
    assert!(!echo_cleared(&format!("{}thanks", body()), &shown));
}

#[test]
fn spaces_and_tabs_in_the_sent_words_do_not_stop_a_chip_from_matching() {
    let scratch = Scratch::new("paste-spaces");
    let sent = format!("please  review\tthis \n\n{}\n\n thanks  a lot", body());
    let shown = transcript(
        &scratch,
        "please review this [Pasted text #1 +18 lines] thanks a lot",
    );
    assert!(echo_cleared(&sent, &shown));
}
