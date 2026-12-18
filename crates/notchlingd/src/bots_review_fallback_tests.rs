use super::*;

fn pick(tool: &str, model: &str) -> Pick {
    (tool.to_string(), model.to_string(), String::new())
}

#[test]
fn the_review_order_keeps_agy_first_then_every_other_usable_tool() {
    let role = [
        pick("codex", "gpt-a"),
        pick("agy", "gemini-a"),
        pick("codex", "gpt-b"),
        pick("agy", "gemini-b"),
    ];
    assert_eq!(
        review_order(&role),
        vec![pick("agy", "gemini-a"), pick("codex", "gpt-a")]
    );
    assert_eq!(
        review_order(&[pick("codex", "gpt-a")]),
        vec![pick("codex", "gpt-a")]
    );
    assert!(review_order(&[]).is_empty());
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
