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

#[test]
fn a_second_card_for_the_open_file_joins_it_and_another_file_asks_first() {
    let open = Path::new("/tmp/fixture/.env");
    let other = Path::new("/tmp/fixture/b.toml");
    assert_eq!(on_ask(Some((open, true)), open), AskStep::Join);
    assert_eq!(on_ask(Some((open, false)), open), AskStep::Join);
    assert_eq!(on_ask(Some((open, true)), other), AskStep::Prompt);
    assert_eq!(on_ask(Some((open, false)), other), AskStep::Open);
    assert_eq!(on_ask(None, other), AskStep::Open);
    let mut consents = vec!["c1".to_string()];
    join_consent(&mut consents, "c1".to_string());
    join_consent(&mut consents, "c2".to_string());
    assert_eq!(consents, vec!["c1".to_string(), "c2".to_string()]);
}

#[cfg(unix)]
#[test]
fn the_same_file_through_a_link_or_dots_is_the_open_one() {
    let dir = std::env::temp_dir().join(format!("nl-app-same-file-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let real = dir.join("a.env");
    std::fs::write(&real, "A=1\n").unwrap();
    let link = dir.join("link.env");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert!(same_file(&real, &link));
    assert!(same_file(&real, &dir.join("sub/../a.env")));
    assert!(!same_file(&real, &dir.join("sub")));
    assert_eq!(on_ask(Some((&real, true)), &link), AskStep::Join);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_failures_are_words_from_the_locale() {
    assert_eq!(failure(Failed::TooBig), t::chat::panel_edit_too_big());
    assert_eq!(failure(Failed::NoFolder), t::chat::panel_edit_no_folder());
    assert_eq!(
        failure(Failed::Io(ErrorKind::PermissionDenied)),
        t::chat::panel_edit_no_permission()
    );
    assert_eq!(
        failure(Failed::Io(ErrorKind::Other)),
        t::chat::panel_edit_write_failed()
    );
}

#[test]
fn one_reveal_choice_covers_viewing_and_editing() {
    assert!(values_hidden(true, false));
    assert!(!values_hidden(true, true));
    assert!(!values_hidden(false, false));
}

#[test]
fn the_header_fits_every_tool_at_the_narrowest_panel() {
    use crate::chat::page_panel::MIN_WIDTH;
    use crate::chat::view::page_panel::header_room;
    let editing_a_secret = 8;
    assert!(header_room(MIN_WIDTH, editing_a_secret) >= 0.0);
    let before = header_room(MIN_WIDTH, 4);
    let viewing = header_room(MIN_WIDTH, 6);
    assert_eq!(
        before - viewing,
        2.0 * (notchling_kit::metric::ICON_BUTTON + 6.0)
    );
}
