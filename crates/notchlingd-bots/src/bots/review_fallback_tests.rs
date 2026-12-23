use super::*;

fn pick(tool: &str, model: &str) -> Pick {
    (tool.to_string(), model.to_string(), String::new())
}

#[test]
fn the_review_order_keeps_agy_first_then_only_tools_that_enforce_tools_off() {
    let role = [
        pick("codex", "gpt-a"),
        pick("claude", "opus-a"),
        pick("agent", "local-a"),
        pick("agy", "gemini-a"),
        pick("codex", "gpt-b"),
        pick("agy", "gemini-b"),
    ];
    let order = review_order(&role);
    let tools: Vec<&str> = order.iter().map(|(tool, _, _)| tool.as_str()).collect();
    assert_eq!(tools, ["agy", "agent"]);
    assert_eq!(order[0], pick("agy", "gemini-a"));
    assert!(!tools.contains(&"codex") && !tools.contains(&"claude"));
    assert!(review_order(&[]).is_empty());
}

#[test]
fn a_role_of_only_codex_gives_no_review_tool_so_the_run_waits() {
    assert!(review_order(&[pick("codex", "gpt-a")]).is_empty());
    let mixed = [pick("claude", "opus-a"), pick("codex", "gpt-a")];
    assert!(review_order(&mixed).is_empty());
    assert!(keeps_tools_off("agy") && keeps_tools_off("agent"));
    assert!(!keeps_tools_off("codex") && !keeps_tools_off("claude"));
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
