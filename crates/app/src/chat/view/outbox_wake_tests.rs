use super::outbox_rows::{bubble_line, status_line};
use crate::chat::outbox::{bubble, Button, OutboxRow};
use serde_json::json;

fn row(why: &str, error: Option<&str>) -> OutboxRow {
    let mut wire = json!({
        "id": "m1", "session": "ab12cd34", "tool": "claude", "kind": "prompt", "text": "go on",
        "state": "waiting", "why": why, "position": 1, "queuedMs": 10_000, "updatedMs": 10_000,
        "via": "chat",
    });
    if let Some(error) = error {
        wire["error"] = json!(error);
    }
    OutboxRow::from_wire(&wire).expect("a row")
}

#[test]
fn a_session_open_in_another_terminal_says_it_can_not_wake_and_why() {
    let held = bubble(&row(
        "wake",
        Some("Can't open — this session is running in another terminal"),
    ));
    assert_eq!(
        held.buttons,
        vec![Button::Retry, Button::Edit, Button::Remove]
    );
    assert_eq!(
        status_line(&held.status),
        "Open somewhere else, so it can't wake. Close it there, trying again"
    );
    assert_eq!(
        bubble_line(&held, 20_000),
        "Open somewhere else, so it can't wake. Close it there, trying again"
    );
}

#[test]
fn any_other_wake_reason_is_shown_as_claude_code_wrote_it() {
    let held = bubble(&row("wake", Some("the job has no conversation left")));
    assert_eq!(
        status_line(&held.status),
        "Couldn't wake the session: the job has no conversation left. Trying again"
    );
}

#[test]
fn a_wake_with_no_reason_still_says_it_could_not_wake() {
    let held = bubble(&row("wake", None));
    assert_eq!(
        status_line(&held.status),
        "Couldn't wake the session. Trying again"
    );
}

#[test]
fn a_plain_retry_keeps_its_own_words() {
    let held = bubble(&row("retry", Some("The session didn't open in time.")));
    assert_eq!(
        status_line(&held.status),
        "Couldn't reach the session, trying again"
    );
}

fn untrusted(folder: Option<&str>) -> OutboxRow {
    let mut wire = json!({
        "id": "m1", "session": "ab12cd34", "tool": "claude", "kind": "prompt", "text": "go on",
        "state": "waiting", "why": "untrusted", "position": 1, "queuedMs": 10_000,
        "updatedMs": 10_000, "via": "chat",
        "error": "Workspace not trusted. Run `claude` in /w/app once and accept the trust prompt, then retry.",
    });
    if let Some(folder) = folder {
        wire["folder"] = json!(folder);
    }
    OutboxRow::from_wire(&wire).expect("a row")
}

#[test]
fn a_folder_claude_code_does_not_trust_offers_trust_folder_and_says_what_to_do_once() {
    let held = bubble(&untrusted(Some("/w/app")));
    assert_eq!(
        held.buttons,
        vec![Button::TrustFolder, Button::Edit, Button::Remove]
    );
    let line = status_line(&held.status);
    assert_eq!(line, "Trust /w/app so Claude Code can wake the session");
    assert!(!line.contains(".."));
    assert_eq!(
        super::outbox_rows::button_label(Button::TrustFolder),
        "Trust Folder"
    );
}

#[test]
fn the_trust_line_names_a_folder_under_home_in_short_form() {
    let home = notchling_platform::paths::home().expect("a home folder");
    let folder = home.join("code").join("news");
    let held = bubble(&untrusted(folder.to_str()));
    assert_eq!(
        status_line(&held.status),
        "Trust ~/code/news so Claude Code can wake the session"
    );
}

#[test]
fn an_untrusted_row_without_a_folder_falls_back_to_the_reason() {
    let held = bubble(&untrusted(None));
    assert_eq!(held.buttons, vec![Button::Edit, Button::Remove]);
    assert!(!status_line(&held.status).contains(".."));
}

#[test]
fn a_wake_reason_ending_in_a_period_gets_no_doubled_period() {
    let held = bubble(&row("wake", Some("it had no conversation left.")));
    assert_eq!(
        status_line(&held.status),
        "Couldn't wake the session: it had no conversation left. Trying again"
    );
}

#[test]
fn a_session_being_woken_says_so() {
    let held = bubble(&row("waking", None));
    assert_eq!(status_line(&held.status), "Waking the session…");
}
