use super::check_kit::{
    check_brief, feedback, fetched_in, verdict, CheckIssue, Verdict, MAX_RETRIES,
};

fn fetched() -> Vec<String> {
    vec![
        "https://weather.example/hanoi".to_string(),
        "https://news.example/a/".to_string(),
    ]
}

#[test]
fn a_clean_brief_with_fetched_links_passes() {
    let text = "- Rain after 3 pm, take an umbrella: https://weather.example/hanoi\n- Chip prices fell again (https://news.example/a).\nDue today: the rent.";
    assert!(check_brief(text, &fetched()).is_empty());
}

#[test]
fn a_link_not_fetched_in_the_run_or_not_https_is_flagged() {
    let text = "- Story: https://other.example/x\n- Old: http://news.example/a";
    let issues = check_brief(text, &fetched());
    assert_eq!(
        issues,
        vec![
            CheckIssue::UnreadLink("https://other.example/x".into()),
            CheckIssue::BadLink("http://news.example/a".into()),
        ]
    );
}

#[test]
fn placeholders_too_many_items_and_too_many_words_are_flagged() {
    let text = "- one [link]\n- two {{city}}\n- three TODO\n- four\n- five\n- six";
    let codes: Vec<&str> = check_brief(text, &[])
        .iter()
        .map(CheckIssue::code)
        .collect();
    assert_eq!(
        codes,
        vec![
            "brief_too_many_items",
            "brief_placeholder",
            "brief_placeholder",
            "brief_placeholder"
        ]
    );
    let long = "word ".repeat(201);
    assert_eq!(
        check_brief(&long, &[]),
        vec![CheckIssue::TooLong { words: 201 }]
    );
    assert_eq!(check_brief("  ", &[]), vec![CheckIssue::Empty]);
}

#[test]
fn a_failed_check_goes_back_at_most_twice_then_ends_with_issues() {
    let issues = vec![CheckIssue::Empty];
    assert_eq!(verdict(&[], 0), Verdict::Pass);
    assert_eq!(verdict(&issues, 0), Verdict::Again { attempt: 1 });
    assert_eq!(verdict(&issues, 1), Verdict::Again { attempt: 2 });
    assert_eq!(verdict(&issues, MAX_RETRIES), Verdict::EndWithIssues);
    assert_eq!(feedback(&issues), "- The brief is empty.");
}

#[test]
fn fetched_links_come_from_the_runs_web_fetch_calls_only() {
    let transcript = [
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"WebFetch","input":{"url":"https://example.com/w","prompt":"x"}}]}}"#,
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"url":"https://example.com/other"}}]}}"#,
        r#"{"type":"user","message":{"content":"see https://example.com/said"}}"#,
        "not json",
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"WebFetch","input":{"url":"https://example.com/w"}}]}}"#,
    ]
    .join("\n");
    let read = fetched_in(&transcript);
    assert_eq!(read, vec!["https://example.com/w".to_string()]);
    let brief = "- Rain at noon. https://example.com/w\n- Trains late. https://example.com/said";
    assert_eq!(
        check_brief(brief, &read),
        vec![CheckIssue::UnreadLink("https://example.com/said".into())]
    );
}
