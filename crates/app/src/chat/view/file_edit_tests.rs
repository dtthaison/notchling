use super::*;
use crate::inbox::model::{target, Target};
use notchling_engine::file_edit::MAX_BYTES;
use serde_json::json;

#[test]
fn refusals_say_why_in_words() {
    assert_eq!(
        refusal(&Refused::TooBig(MAX_BYTES + 1)),
        t::chat::panel_edit_too_big()
    );
    assert_eq!(refusal(&Refused::Binary), t::chat::panel_edit_binary());
    assert_eq!(refusal(&Refused::Missing), t::chat::panel_edit_gone());
}

#[test]
fn only_whole_text_bodies_can_be_edited() {
    let text = |cut| Body::Text {
        text: "a".into(),
        cut,
    };
    assert!(can_edit(&text(false)));
    assert!(!can_edit(&text(true)));
    assert!(!can_edit(&Body::Other));
    assert!(!can_edit(&Body::Loading));
    assert_eq!(shown_text(&text(false)), Some("a"));
    assert_eq!(shown_text(&Body::Other), None);
}

#[test]
fn an_edit_card_opens_the_editor_with_its_consent() {
    let open = json!({"consent": "c7", "kind": "file_edit", "file_edit": "/tmp/fixture/.env"});
    assert_eq!(
        target(&open),
        Some(Target::FileEdit {
            consent: "c7".into(),
            path: "/tmp/fixture/.env".into()
        })
    );
    assert_eq!(target(&json!({"file_edit": "/tmp/fixture/.env"})), None);
}

#[test]
fn the_editor_fits_the_window_so_its_own_scroll_follows_the_caret() {
    assert_eq!(editor_rows(0.0), MIN_ROWS);
    assert_eq!(editor_rows(ABOVE + LINE * 10.0), 10);
    assert_eq!(editor_rows(ABOVE + LINE * 10.5), 10);
    assert!(editor_rows(900.0) > editor_rows(600.0));
}
