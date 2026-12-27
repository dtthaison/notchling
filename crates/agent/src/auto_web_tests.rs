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
fn a_url_carrying_a_github_token_of_the_new_shape_asks() {
    let body = "QWJDZEVmR2hJaktsTW5PcFFyU3RVdld4WXpf".repeat(8);
    for kind in ["ghs_", "ghp_", "gho_", "ghu_", "github_pat_"] {
        let token = format!("{kind}1234567_eyJGYWtlIjoiMSJ9.eyJNYWRl_{body}.U2ln-RmFrZQ");
        for url in [
            format!("https://x.example/p/{token}"),
            format!("https://x.example/p/{token}/y.git"),
            format!("https://x.example/?q={token}"),
        ] {
            assert!(
                fetch(&url).is_some_and(|why| why.contains(SECRET_URL)),
                "{url}"
            );
        }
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
fn an_mcp_tool_that_may_change_something_is_known_by_its_name() {
    for tool in [
        "mcp__github__create_issue",
        "mcp__db__deleteRow",
        "mcp__mail__send_message",
        "mcp__x__run",
    ] {
        assert!(mcp_writes(tool), "{tool}");
        assert_eq!(mcp(Class::Mcp, tool, json!({})), None, "{tool}");
        assert_eq!(mcp(Class::McpRead, tool, json!({})), None, "{tool}");
    }
    for tool in [
        "mcp__github__get_issue",
        "mcp__db__listTables",
        "mcp__docs__search",
        "mcp__x__read-file",
        "mcp__x__weather",
    ] {
        assert!(!mcp_writes(tool), "{tool}");
        assert_eq!(mcp(Class::Mcp, tool, json!({"id": 4})), None, "{tool}");
    }
    assert!(mcp(
        Class::McpRead,
        "mcp__web__fetch",
        json!({"url": "https://x.example/?token=abc"})
    )
    .is_some_and(|why| why.contains(SECRET_URL)));
}

#[test]
fn annotations_decide_which_mcp_tools_only_read() {
    let read_only = |annotations: Value| {
        crate::mcp::client::ToolDef::from_server(&json!({"name": "x", "annotations": annotations}))
            .map(|def| def.read_only)
    };
    assert_eq!(read_only(json!({"readOnlyHint": true})), Some(true));
    assert_eq!(
        read_only(json!({"readOnlyHint": true, "destructiveHint": false})),
        Some(true)
    );
    assert_eq!(
        read_only(json!({"readOnlyHint": true, "destructiveHint": true})),
        Some(false)
    );
    assert_eq!(read_only(json!({"destructiveHint": false})), Some(false));
    assert_eq!(read_only(json!({})), Some(false));
}

#[test]
fn a_write_verb_anywhere_in_the_name_counts() {
    for tool in [
        "mcp__db__get_or_create_user",
        "mcp__fs__search_and_replace",
        "mcp__x__list_and_delete",
        "mcp__x__getOrCreateUser",
        "mcp__x__list-then-set",
        "mcp__x__find_and_apply",
        "mcp__x__readAndPublish",
        "mcp__git__get_and_push",
        "mcp__x__list_and_execute",
        "mcp__x__get_or_save_config",
        "mcp__x__search_and_approve",
        "mcp__x__find_and_commit",
        "mcp__x__readThenDeploy",
        "mcp__x__get_and_revoke",
        "mcp__x__list_and_invite",
        "mcp__x__fetch_and_sync",
    ] {
        assert!(!mcp_reads(tool), "{tool}");
        assert!(mcp_writes(tool), "{tool}");
    }
    for tool in [
        "mcp__x__get_settings",
        "mcp__x__list_runners",
        "mcp__x__readDataset",
        "mcp__x__search_posts",
        "mcp__notion__notion-get-context",
        "mcp__x__issues_list",
    ] {
        assert!(mcp_reads(tool), "{tool}");
    }
}

#[test]
fn a_read_tool_given_a_secret_path_asks() {
    let folder = Path::new("/w/p");
    let read =
        |tool: &str, input: Value| hard_ask(Class::McpRead, tool, &input, false, Some(folder));
    for (tool, input) in [
        ("mcp__fs__read_file", json!({"path": ".env"})),
        ("mcp__fs__read_file", json!({"path": "~/.ssh/id_rsa"})),
        (
            "mcp__fs__get_file",
            json!({"files": ["src/a.rs", "config/.env.local"]}),
        ),
        (
            "mcp__fs__read_text",
            json!({"opts": {"path": "/w/p/certs/server.pem"}}),
        ),
        (
            "mcp__fs__read_resource",
            json!({"uri": "file:///Users/me/.ssh/id_rsa"}),
        ),
        (
            "mcp__fs__read_resource",
            json!({"uri": "FILE:///home/me/.aws/credentials"}),
        ),
        ("mcp__fs__read_file", json!({"name": "id_ed25519"})),
        ("mcp__fs__read_file", json!({"name": "credentials"})),
        ("mcp__fs__read_file", json!({"name": ".netrc"})),
        ("mcp__fs__read_file", json!({"name": ".pgpass"})),
        ("mcp__fs__read_file", json!({"name": "id_rsa"})),
    ] {
        assert!(
            read(tool, input.clone()).is_some_and(|why| why.contains(SECRET_READ)),
            "{tool} {input}"
        );
    }
    for (tool, input) in [
        ("mcp__fs__read_file", json!({"path": "src/main.rs"})),
        ("mcp__db__get_row", json!({"id": "id_42"})),
        (
            "mcp__fs__read_resource",
            json!({"uri": "file:///w/p/src/main.rs"}),
        ),
        (
            "mcp__web__fetch",
            json!({"url": "https://x.example/docs/credentials-guide"}),
        ),
        ("mcp__docs__search", json!({"query": "rotate a token"})),
    ] {
        assert_eq!(read(tool, input.clone()), None, "{tool} {input}");
    }
}
