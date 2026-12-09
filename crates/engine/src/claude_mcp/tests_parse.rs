use super::*;

const LIST: &str = "Checking MCP server health…\n\n\
claude.ai Claude Docs: https://api.anthropic.com/v1/pages/mcp - ✔ Connected\n\
muse: /Users/x/go/bin/muse-mcp - ✔ Connected\n\
deepwiki: https://mcp.deepwiki.com/mcp (HTTP) - ✔ Connected\n\
legacy: https://old.example.com/sse (SSE) - ✗ Failed to connect\n\
wfhub: https://hub.example.com/mcp (HTTP) - ! Needs authentication\n\
shardx: ssh -o BatchMode=yes root@host run.sh - ✔ Connected\n\
shared: /bin/tool --flag - ⏸ Pending approval\n\
cold: /bin/cold - Not checked\n";

#[test]
fn list_rows_have_kind_and_state() {
    let rows = parse_list(LIST);
    let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "claude.ai Claude Docs",
            "muse",
            "deepwiki",
            "legacy",
            "wfhub",
            "shardx",
            "shared",
            "cold"
        ]
    );
    assert_eq!(rows[0].kind, Kind::Stdio);
    assert_eq!(rows[0].target, "https://api.anthropic.com/v1/pages/mcp");
    assert_eq!(rows[2].kind, Kind::Http);
    assert_eq!(rows[2].target, "https://mcp.deepwiki.com/mcp");
    assert_eq!(rows[3].kind, Kind::Sse);
    assert_eq!(rows[3].state, State::Failed);
    assert_eq!(rows[3].reason, "Failed to connect");
    assert_eq!(rows[4].state, State::NeedsSignIn);
    assert_eq!(rows[5].state, State::Connected);
    assert_eq!(rows[5].reason, "");
    assert_eq!(rows[6].state, State::PendingApproval);
    assert_eq!(rows[7].state, State::NotChecked);
    assert!(rows.iter().all(|r| r.scope.is_none()));
}

#[test]
fn nothing_configured_is_no_rows() {
    assert!(parse_list("No MCP servers configured.\n").is_empty());
    assert!(parse_list("").is_empty());
}

#[test]
fn get_has_scope_and_state() {
    let out = "notion:\n  Scope: User config (available in all your projects)\n  Status: ! Needs authentication\n  Type: http\n  URL: https://mcp.notion.com/mcp\n\nTo remove this server, run: claude mcp remove notion -s user\n";
    let row = parse_get(out).unwrap();
    assert_eq!(row.name, "notion");
    assert_eq!(row.scope, Some(Scope::User));
    assert_eq!(row.state, State::NeedsSignIn);
    assert_eq!(row.kind, Kind::Http);
    assert_eq!(row.target, "https://mcp.notion.com/mcp");
    let local = "x:\n  Scope: Local config (private to you in this project)\n  Status: ⏸ Pending approval\n  Type: stdio\n  Command: /bin/x\n";
    let row = parse_get(local).unwrap();
    assert_eq!(row.scope, Some(Scope::Local));
    assert_eq!(row.state, State::PendingApproval);
    assert_eq!(row.target, "/bin/x");
    let project = "y:\n  Scope: Project config (shared via .mcp.json)\n  Status: ✔ Connected\n  Type: sse\n  URL: https://a.example.com/sse\n";
    assert_eq!(parse_get(project).unwrap().scope, Some(Scope::Project));
    assert!(parse_get("No MCP server found with name: z\n").is_none());
}

#[test]
fn the_escaped_url_loses_its_entities() {
    let out = "Starting authentication for \"notion\"…\nVisit this URL to authorize:\n  https://mcp.notion.com/authorize?response_type=code&amp;client_id=https%3A%2F%2Fclaude.ai%2Foauth&amp;code_challenge=abc&amp;redirect_uri=http%3A%2F%2Flocalhost%3A63833%2Fcallback\n\nWaiting for authorization…\n";
    assert_eq!(
        login_url(out).unwrap(),
        "https://mcp.notion.com/authorize?response_type=code&client_id=https%3A%2F%2Fclaude.ai%2Foauth&code_challenge=abc&redirect_uri=http%3A%2F%2Flocalhost%3A63833%2Fcallback"
    );
}

#[test]
fn a_terminal_link_gives_one_clean_url() {
    let out = "Visit this URL to authorize:\n  \u{1b}]8;;https://mcp.notion.com/authorize?a=1&b=2\u{1b}\\\u{1b}[94mhttps://mcp.notion.com/authorize?a=1&b=2\u{1b}[39m\u{1b}]8;;\u{1b}\\\n\nWaiting for authorization… (^C to cancel)\n";
    assert_eq!(
        login_url(out).unwrap(),
        "https://mcp.notion.com/authorize?a=1&b=2"
    );
}

#[test]
fn a_url_still_arriving_is_not_taken() {
    assert_eq!(login_url("Visit:\n  https://mcp.notion.com/auth"), None);
}

#[test]
fn only_https_is_taken() {
    assert_eq!(login_url("Visit http://evil.example.com/x\n"), None);
    assert_eq!(login_url("no link here\n"), None);
    assert_eq!(login_url("see https://\n"), None);
}

#[test]
fn entities_decode_in_other_forms() {
    assert_eq!(
        login_url("https://a.example.com/?x=1&#38;y=2&#x26;z=3&lt;\n").unwrap(),
        "https://a.example.com/?x=1&y=2&z=3<"
    );
}
