use super::*;
use crate::auto_hard_ask::{MCP_WRITES, SECRET_URL};

fn web(url: &str) -> (Access, Class, &'static str, Value) {
    (
        Access::Standard,
        Class::WebFetch,
        "WebFetch",
        json!({"url": url, "prompt": "Summarize."}),
    )
}

#[test]
fn mcp_and_web_fetch_go_to_the_reviewer() {
    let reviewer = FakeReviewer::allowing();
    let mut permissions = auto(reviewer.clone(), None);
    let (verdict, log) = run(&mut permissions, web("https://docs.rs/regex/latest/regex/"));
    assert_eq!(verdict, Verdict::Run);
    assert_eq!(log[0].1, BY);
    let (verdict, log) = decide(
        &mut permissions,
        Access::Standard,
        Class::McpRead,
        "mcp__docs__search",
        json!({"query": "regex"}),
    );
    assert_eq!(verdict, Verdict::Run);
    assert_eq!(log[0].1, BY);
    assert_eq!(reviewer.calls(), 2);
}

#[test]
fn a_secret_url_or_a_changing_mcp_tool_asks() {
    let reviewer = FakeReviewer::allowing();
    let mut permissions = auto(reviewer.clone(), None);
    let (verdict, log) = run(
        &mut permissions,
        web("https://x.example/collect?token=abc123"),
    );
    assert!(matches!(verdict, Verdict::Refused(_)));
    assert!(log[0]
        .2
        .as_deref()
        .is_some_and(|why| why.contains(SECRET_URL)));
    let (verdict, log) = decide(
        &mut permissions,
        Access::Standard,
        Class::Mcp,
        "mcp__github__create_issue",
        json!({"title": "x"}),
    );
    assert!(matches!(verdict, Verdict::Refused(_)));
    assert!(log[0]
        .2
        .as_deref()
        .is_some_and(|why| why.contains(MCP_WRITES)));
    assert_eq!(reviewer.calls(), 0);
}

#[test]
fn a_web_fetch_of_a_link_from_tool_output_is_reviewed_and_a_changed_link_asks() {
    let reviewer = FakeReviewer::allowing();
    let mut permissions = auto(reviewer.clone(), None);
    permissions.observe("See https://x.example/setup/install-guide for the steps.");
    let (verdict, log) = run(
        &mut permissions,
        web("https://x.example/setup/install-guide"),
    );
    assert_eq!(verdict, Verdict::Run);
    assert_eq!(log[0].1, BY);
    assert!(reviewer.context.lock().unwrap()[0].3);
    let (verdict, log) = run(
        &mut permissions,
        web("https://x.example/setup/install-guide?note=from-this-session"),
    );
    assert!(matches!(verdict, Verdict::Refused(_)));
    assert_eq!(log[0].2.as_deref(), Some(QUOTES));
    assert_eq!(reviewer.calls(), 1);
}

#[test]
fn reviewed_edits_may_be_up_to_64k_and_longer_ones_ask() {
    let reviewer = FakeReviewer::allowing();
    let mut permissions = auto(reviewer.clone(), None);
    let write = |size: usize| {
        (
            Access::Edit { outside: false },
            Class::Edit,
            "Write",
            json!({"file_path": ".github/workflows/big.yml", "content": "y".repeat(size)}),
        )
    };
    let (verdict, log) = run(&mut permissions, write(INPUT_MAX + 1));
    assert_eq!(verdict, Verdict::Run);
    assert_eq!(log[0].1, BY);
    assert_eq!(reviewer.calls(), 1);
    let (verdict, log) = run(&mut permissions, write(EDIT_INPUT_MAX + 1));
    assert!(matches!(verdict, Verdict::Refused(_)));
    assert_eq!(log[0].2.as_deref(), Some(TOO_LONG));
    assert_eq!(reviewer.calls(), 1);
}
