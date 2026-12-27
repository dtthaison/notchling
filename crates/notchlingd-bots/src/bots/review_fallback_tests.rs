use super::*;

fn pick(tool: &str, model: &str) -> Pick {
    (tool.to_string(), model.to_string(), String::new())
}

#[test]
fn a_quota_wall_then_a_plain_failure_is_still_a_limit() {
    let wall = ReviewError::Limit { resets_at: 100 };
    let first = [wall.clone(), ReviewError::Failed];
    assert_eq!(final_error(&first), wall);
    let later = ReviewError::ReplyLimit { resets_at: 300 };
    let sooner = ReviewError::Limit { resets_at: 200 };
    let mixed = [ReviewError::Failed, later, sooner.clone()];
    assert_eq!(final_error(&mixed), sooner);
    let plain = [ReviewError::Failed, ReviewError::Failed];
    assert_eq!(final_error(&plain), ReviewError::Failed);
    assert_eq!(final_error(&[]), ReviewError::Failed);
}

#[test]
fn a_tool_that_fails_to_start_or_is_out_of_quota_falls_back() {
    assert!(falls_back(&ReviewError::Failed));
    assert!(falls_back(&ReviewError::Limit { resets_at: 5 }));
    assert!(falls_back(&ReviewError::ReplyLimit { resets_at: 5 }));
    assert!(!falls_back(&ReviewError::Cancelled));
    assert!(!falls_back(&ReviewError::Unparsable));
    assert!(!falls_back(&ReviewError::NoPick));
}

#[test]
fn the_note_says_why_the_first_tool_failed_and_what_was_used() {
    assert_eq!(fallback_note(&[], Some(&pick("agy", "g"))), None);
    let tried = vec!["agy g failed: it did not start or gave no reply".to_string()];
    let note = fallback_note(&tried, Some(&pick("codex", "gpt-a"))).expect("note");
    assert!(note.starts_with("agy g failed"), "{note}");
    assert!(note.ends_with("used codex gpt-a"), "{note}");
    let none = fallback_note(&tried, None).expect("note");
    assert!(none.ends_with("no other tool worked"), "{none}");
    assert_eq!(failure_of(""), "it did not start or gave no reply");
    let error = r#"{"reply":"","error":"agy can't run now: quota, resets in 2h"}"#;
    assert!(failure_of(error).contains("can't run now"));
}

#[test]
fn a_failure_cut_in_the_middle_of_an_email_keeps_none_of_it() {
    let words = "w".repeat(MAX_NOTE - 20);
    let error = serde_json::json!({
        "reply": "",
        "error": format!("{words} carol.jones@private.example.com"),
    });
    let why = failure_of(&error.to_string());
    assert!(why.starts_with(&words), "{why}");
    assert!(!why.contains("jones"), "{why}");
}
