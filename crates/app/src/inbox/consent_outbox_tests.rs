use super::outbox_line;
use serde_json::json;

#[test]
fn an_edit_card_shows_the_old_and_the_new_text() {
    let line = outbox_line(
        "consent-outbox-edit",
        &json!({"old": "run the tests", "new": "run the fast tests"}),
    )
    .unwrap();
    assert!(line.contains("run the tests"), "{line}");
    assert!(line.contains("run the fast tests"), "{line}");
    assert!(line.contains('→'), "{line}");
}

#[test]
fn the_message_line_names_the_session_and_the_text() {
    let line = outbox_line(
        "consent-outbox-message",
        &json!({"name": "shop", "text": "hello"}),
    )
    .unwrap();
    assert!(line.contains("shop") && line.contains("hello"), "{line}");
}

#[test]
fn every_action_line_has_words_and_a_missing_arg_shows_nothing() {
    for line in [
        "consent-outbox-remove",
        "consent-outbox-hold",
        "consent-outbox-release",
        "consent-outbox-resend",
    ] {
        assert!(!outbox_line(line, &json!({})).unwrap().is_empty(), "{line}");
    }
    let discard = outbox_line(
        "consent-outbox-discard",
        &json!({"count": "3", "name": "shop", "text": "hello"}),
    )
    .unwrap();
    assert!(
        discard.contains('3') && discard.contains("shop"),
        "{discard}"
    );
    assert!(outbox_line("consent-outbox-edit", &json!({"old": "a"})).is_none());
    assert!(outbox_line("consent-something-else", &json!({})).is_none());
}
