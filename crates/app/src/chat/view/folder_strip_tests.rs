use notchling_locale as t;

use super::folder_strip::gone_note;
use crate::testutil::Scratch;

#[test]
fn a_missing_folder_gets_a_dim_note_naming_it() {
    let s = Scratch::new("terminal-folder-gone");
    let path = s.path().join("deleted").to_string_lossy().into_owned();
    let note = gone_note(&path).expect("a note");
    assert!(note.contains(&t::chat::terminal_folder_gone(&path)));
    assert!(note.starts_with("\x1b[2m") && note.ends_with("\x1b[0m\r\n"));
}

#[test]
fn an_existing_or_empty_folder_gets_no_note() {
    let s = Scratch::new("terminal-folder-here");
    assert_eq!(gone_note(&s.path().to_string_lossy()), None);
    assert_eq!(gone_note(""), None);
}
