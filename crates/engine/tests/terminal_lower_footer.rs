use notchling_engine::chrome::menu;
use notchling_engine::terminal::permission_dialog::{self, Decision};
use notchling_engine::terminal::{ask_dialog, dialog_open, TerminalScreen};
use std::path::Path;

fn rule() -> String {
    "─".repeat(120)
}

fn owned(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|s| s.to_string()).collect()
}

fn screen_of(lines: &[String]) -> TerminalScreen {
    let mut screen = TerminalScreen::new(50, 200);
    screen.feed(lines.join("\r\n").as_bytes());
    screen
}

fn lower_case_question() -> Vec<String> {
    let rule = rule();
    owned(&[
        "❯ Ask me one question.",
        &rule,
        " ☐ Size",
        "",
        "Pick a size?",
        "",
        "❯ 1. Small",
        "     Choose the small size.",
        "  2. Large",
        "     Choose the large size.",
        "  3. Type something.",
        &rule,
        "  4. Chat about that",
        "",
        "enter to select · ↑/↓ to navigate · esc to cancel",
    ])
}

#[test]
fn a_question_with_a_lower_case_footer_is_open_and_shown() {
    let lines = lower_case_question();
    let page = ask_dialog::page(&lines).expect("a page");
    assert_eq!(page.question, "Pick a size?");
    assert_eq!(page.options, ["Small", "Large"]);
    assert!(ask_dialog::shows("Pick a size?", &lines));
    assert!(dialog_open(&screen_of(&lines)));
}

#[test]
fn lower_case_prose_without_a_hint_row_is_no_footer() {
    let rule = rule();
    let lines = owned(&[
        &rule,
        "Pick a size?",
        "❯ 1. Small",
        "  2. Large",
        "  3. Type something.",
        "press esc to cancel the run",
    ]);
    assert_eq!(ask_dialog::page(&lines), None);
    assert!(!dialog_open(&screen_of(&lines)));
}

#[test]
fn a_permission_dialog_with_a_lower_case_footer_is_open_and_read() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/permission-made-up/edit.txt");
    let text = std::fs::read_to_string(&path).expect("fixture");
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    lines.push(String::new());
    lines.push(" enter to confirm · esc to cancel".to_string());
    assert!(dialog_open(&screen_of(&lines)), "the reply path refuses it");
    let d = permission_dialog::read(&lines).expect("a dialog");
    assert_eq!(d.question, "Do you want to make this edit to main.rs?");
    assert_eq!(d.option_for(Decision::Allow).map(|o| o.number), Some(1));
    assert_eq!(d.option_for(Decision::Deny).map(|o| o.number), Some(3));
}

#[test]
fn the_chrome_menu_is_open_with_a_lower_case_close_hint() {
    let lines = owned(&[
        "Claude in Chrome",
        "",
        "  Status: Enabled",
        "  esc to close",
    ]);
    assert!(menu::is_open(&lines));
    assert!(!menu::is_open(&owned(&[
        "Claude in Chrome",
        "  Status: Enabled"
    ])));
}
