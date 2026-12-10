use notchling_engine::chrome::menu;
use notchling_engine::reply::keys;
use notchling_engine::terminal::permission_dialog::{self, Decision};
use notchling_engine::terminal::screen_dialog::{self, loose_footer};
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
        &rule(),
        "Claude in Chrome",
        "",
        "  Status: Enabled",
        "  ↑/↓ to navigate · enter to select · esc to close",
    ]);
    assert!(menu::is_open(&lines));
    assert!(!menu::is_open(&owned(&[
        "Claude in Chrome",
        "  Status: Enabled"
    ])));
}

fn closed_by(footer: &str) -> Vec<String> {
    let rule = rule();
    owned(&[
        &rule,
        "Pick a size?",
        "❯ 1. Small",
        "  2. Large",
        "  3. Type something.",
        &rule,
        "  4. Chat about that",
        "",
        footer,
    ])
}

fn nothing_open(lines: &[String]) {
    assert_eq!(ask_dialog::page(lines), None, "{lines:?}");
    assert!(!dialog_open(&screen_of(lines)), "{lines:?}");
    assert!(!keys::dialog_open(lines), "{lines:?}");
}

#[test]
fn one_hint_in_a_status_row_is_no_footer() {
    for row in [
        "(4s · esc to cancel)",
        "done · press enter to confirm",
        "4s · esc to cancel",
    ] {
        nothing_open(&closed_by(row));
        assert!(!loose_footer(row), "{row}");
    }
}

#[test]
fn esc_to_interrupt_never_opens_a_dialog() {
    nothing_open(&closed_by("enter to confirm · esc to interrupt"));
    assert!(!loose_footer("enter to confirm · esc to interrupt"));
}

#[test]
fn enter_to_confirm_outside_a_footer_is_not_a_marker() {
    let lines = owned(&["x", "Press Enter to confirm the edit", "done"]);
    assert!(!keys::dialog_open(&lines));
    assert!(!dialog_open(&screen_of(&lines)));
}

#[test]
fn a_counter_is_not_a_key_hint() {
    for row in ["esc to cancel · 3/10", "(1/3) · enter to confirm"] {
        assert!(!loose_footer(row), "{row}");
        nothing_open(&closed_by(row));
        assert!(screen_dialog::shown(&[row.to_string()]).is_none(), "{row}");
    }
    assert!(loose_footer("enter to confirm · esc to cancel · 3/10"));
}

#[test]
fn a_menu_with_one_lower_case_hint_is_not_open_and_desc_to_is_no_hint() {
    let single = owned(&["Claude in Chrome", "  Status: Enabled", "  esc to close"]);
    assert!(!menu::is_open(&single));
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/chrome/menu-on.txt");
    let text = std::fs::read_to_string(&path).expect("fixture");
    let lines: Vec<String> = text
        .lines()
        .skip(1)
        .map(|l| {
            if l.trim_start().starts_with("For one session") {
                "  desc to try, then press on".to_string()
            } else {
                l.to_string()
            }
        })
        .collect();
    let read = menu::read(&lines).expect("a menu");
    assert!(read
        .notice
        .is_some_and(|n| n.starts_with("desc to try, then press on")));
}

fn closed_by_rows(footer: &[&str]) -> Vec<String> {
    let mut lines = closed_by("");
    lines.pop();
    lines.extend(footer.iter().map(|row| row.to_string()));
    lines
}

fn open_everywhere(lines: &[String]) {
    let page = ask_dialog::page(lines).expect("a page");
    assert_eq!(page.question, "Pick a size?", "{lines:?}");
    assert_eq!(page.options, ["Small", "Large"], "{lines:?}");
    assert!(dialog_open(&screen_of(lines)), "{lines:?}");
    assert!(keys::dialog_open(lines), "{lines:?}");
}

#[test]
fn a_lower_case_step_counter_is_a_counter() {
    for row in [
        "step 1 of 2 · enter to select · esc to cancel",
        "enter to confirm · esc to cancel (step 1 of 2)",
    ] {
        assert!(loose_footer(row), "{row}");
        open_everywhere(&closed_by(row));
    }
}

#[test]
fn any_lower_case_footer_marks_a_dialog() {
    for row in [
        "↑↓ to navigate · esc to exit",
        "enter to submit · shift+tab to go back",
    ] {
        open_everywhere(&closed_by(row));
    }
}

#[test]
fn a_wrapped_or_boxed_lower_case_footer_marks_a_dialog() {
    open_everywhere(&closed_by_rows(&[
        "enter to select · tab/arrow keys to",
        "navigate · esc to cancel",
    ]));
    open_everywhere(&closed_by_rows(&[
        "│ enter to select · ↑/↓ to navigate · esc to cancel │",
    ]));
}

#[test]
fn the_chrome_menu_is_open_with_a_wrapped_or_boxed_lower_case_close_hint() {
    let wrapped = ["  ↑/↓ to navigate · enter to select · esc to", "  close"];
    let boxed = ["│ ↑/↓ to navigate · enter to select · esc to close │"];
    for footer in [&wrapped[..], &boxed[..]] {
        let mut lines = owned(&[&rule(), "Claude in Chrome", "", "  Status: Enabled"]);
        lines.extend(footer.iter().map(|row| row.to_string()));
        assert!(menu::is_open(&lines), "{lines:?}");
    }
}

#[test]
fn a_lower_case_footer_of_symbol_and_modifier_keys_marks_a_dialog() {
    for row in [
        "↑/↓ to navigate · ctrl+c to cancel",
        "↑/↓ to navigate · shift+tab to go back",
    ] {
        open_everywhere(&closed_by(row));
    }
}

#[test]
fn a_lower_case_footer_is_not_joined_across_a_blank_or_a_rule() {
    let rule = rule();
    for gap in ["", rule.as_str()] {
        nothing_open(&closed_by_rows(&[
            "type to use",
            gap,
            "· enter to continue",
        ]));
    }
}

#[test]
fn a_lower_case_footer_after_output_or_above_a_prompt_is_not_a_dialog() {
    let rule = rule();
    nothing_open(&owned(&[
        "⏺ The menu you will see:",
        "  Use the arrows to move.",
        "  ↑/↓ to navigate · esc to close",
    ]));
    nothing_open(&owned(&[
        "  The menu says:",
        "  enter to confirm · esc to cancel",
        &rule,
        "❯",
        &rule,
        "  ? for shortcuts",
    ]));
}

#[test]
fn a_wrapped_lower_case_esc_footer_is_a_hint() {
    let lines = owned(&[
        &rule(),
        "Working on it",
        "↑/↓ to navigate · enter to select · esc to",
        "close",
    ]);
    assert!(matches!(
        screen_dialog::shown(&lines),
        Some(screen_dialog::Shown::Hint(_))
    ));
    assert!(screen_dialog::closable(&lines, false).is_some());
}

#[test]
fn a_wrapped_lower_case_menu_footer_is_not_a_notice() {
    let lines = owned(&[
        &rule(),
        "Claude in Chrome",
        "",
        "  Status:      ✔ enabled",
        "  By default:  ◯ off",
        "",
        "  ❯ Choose browser",
        "    Reconnect extension",
        "",
        "  ↑/↓ to navigate ·",
        "  enter to select · esc to close",
    ]);
    assert_eq!(menu::read(&lines).expect("a menu").notice, None);
}

#[test]
fn title_case_esc_to_interrupt_never_offers_esc() {
    let row = "Enter to confirm · Esc to interrupt";
    nothing_open(&closed_by(row));
    let lines = owned(&[&rule(), "Working", row]);
    assert!(screen_dialog::shown(&lines).is_none());
    assert!(screen_dialog::closable(&lines, false).is_none());
}

#[test]
fn an_unframed_lower_case_footer_is_not_a_dialog() {
    nothing_open(&owned(&[
        "Here is what the screen will say:",
        "  enter to confirm · esc to cancel",
    ]));
    let rule = rule();
    let mut long = vec![rule.as_str()];
    long.extend(std::iter::repeat_n("  more of a long reply", 45));
    long.push("  enter to confirm · esc to cancel");
    nothing_open(&owned(&long));
    assert!(screen_dialog::closable(&owned(&long), false).is_none());
}

#[test]
fn an_unframed_lower_case_esc_footer_is_no_hint() {
    let lines = owned(&[
        "⏺ Here is what it says:",
        "  enter to confirm · esc to cancel",
    ]);
    assert!(screen_dialog::shown(&lines).is_none());
    assert!(screen_dialog::closable(&lines, false).is_none());
}

#[test]
fn an_echoed_prompt_does_not_frame_a_lower_case_footer() {
    let lines = owned(&[
        "❯ what does this footer mean?",
        "  enter to confirm · esc to cancel",
    ]);
    nothing_open(&lines);
    assert!(screen_dialog::shown(&lines).is_none());
}
