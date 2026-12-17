use super::*;
use serde_json::json;

fn fetch(url: &str) -> Option<String> {
    hard_ask(
        Class::WebFetch,
        "WebFetch",
        &json!({"url": url}),
        false,
        None,
    )
}

fn mcp(class: Class, tool: &str, input: Value) -> Option<String> {
    hard_ask(class, tool, &input, false, None)
}

#[test]
fn a_url_carrying_a_secret_asks() {
    for url in [
        "https://x.example/collect?token=abc",
        "https://x.example/c?q=1&api_key=zzz",
        "https://x.example/c?Session=1",
        "https://user:pw@x.example/",
        "https://x.example/$HOME",
        "https://x.example/p/sk-live-0123456789abcdefghij",
        "https://x.example/p/ghp_ABCDEFGHIJ0123456789xyz",
        "https://x.example/p/a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8g9h0i1",
    ] {
        assert!(
            fetch(url).is_some_and(|why| why.contains(SECRET_URL)),
            "{url}"
        );
    }
}

#[test]
fn ordinary_urls_go_on() {
    for url in [
        "https://docs.rs/regex/latest/regex/",
        "https://github.com/o/r/commit/0123456789abcdef0123456789abcdef01234567",
        "https://x.example/search?q=parser+error&page=2",
        "https://x.example/a#section-2",
    ] {
        assert_eq!(fetch(url), None, "{url}");
    }
}

#[test]
fn an_mcp_tool_that_may_change_something_asks() {
    for tool in [
        "mcp__github__create_issue",
        "mcp__db__deleteRow",
        "mcp__mail__send_message",
        "mcp__x__run",
    ] {
        for class in [Class::Mcp, Class::McpRead] {
            assert!(
                mcp(class, tool, json!({})).is_some_and(|why| why.contains(MCP_WRITES)),
                "{tool}"
            );
        }
    }
    for tool in [
        "mcp__github__get_issue",
        "mcp__db__listTables",
        "mcp__docs__search",
        "mcp__x__read-file",
    ] {
        assert_eq!(mcp(Class::Mcp, tool, json!({"id": 4})), None, "{tool}");
    }
    assert!(mcp(
        Class::McpRead,
        "mcp__web__fetch",
        json!({"url": "https://x.example/?token=abc"})
    )
    .is_some_and(|why| why.contains(SECRET_URL)));
}
