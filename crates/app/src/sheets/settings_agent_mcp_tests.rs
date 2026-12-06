use super::*;
use std::fs;

#[test]
fn a_command_with_env_references_becomes_a_server() {
    let args = parse_add("docs DOCS_TOKEN=vault:docs-token npx -y docs-server").unwrap();
    assert_eq!(args["name"], "docs");
    assert_eq!(args["server"]["command"], "npx");
    assert_eq!(args["server"]["args"], json!(["-y", "docs-server"]));
    assert_eq!(args["server"]["env"]["DOCS_TOKEN"], "${vault:docs-token}");
}

#[test]
fn an_address_becomes_an_http_server_and_plain_http_is_marked() {
    let secure = parse_add("web https://example.com/mcp Authorization=vault:web").unwrap();
    assert_eq!(secure["server"]["type"], "http");
    assert_eq!(secure["server"]["headers"]["Authorization"], "${vault:web}");
    assert!(secure["server"].get("allowHttp").is_none());
    let plain = parse_add("local http://127.0.0.1:8080/mcp").unwrap();
    assert_eq!(plain["server"]["allowHttp"], true);
}

#[test]
fn text_without_a_command_or_address_is_refused() {
    for text in ["", "docs", "docs A=vault:a"] {
        assert_eq!(parse_add(text).unwrap_err(), t::settings::mcp_bad_text());
    }
}

#[test]
fn rows_show_the_kind_the_summary_and_the_vault_entries_only() {
    let lines = lines_of(&json!({"servers": [
        {"name": "docs", "kind": "stdio", "summary": "npx -y docs", "secrets": ["docs-token"]},
        {"name": "web", "kind": "http", "summary": "https://example.com/mcp", "secrets": []}]}));
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].name, "docs");
    assert_eq!(lines[0].kind, "stdio");
    assert_eq!(vault_note(&lines[0]).as_deref(), Some("Vault: docs-token"));
    assert_eq!(vault_note(&lines[1]), None);
    assert!(lines_of(&json!({})).is_empty());
}

#[test]
fn import_reads_claude_code_from_the_given_home_and_turns_secrets_into_references() {
    let home = std::env::temp_dir().join(format!("nl-mcp-import-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let config = json!({"mcpServers": {"docs": {"command": "npx", "args": ["-y", "docs"],
        "env": {"DOCS_TOKEN": "sk-live-0123456789abcdef0123"}}}});
    fs::write(home.join(".claude.json"), config.to_string()).unwrap();
    let found = import::read(Source::Claude, &home, None);
    let calls = import_calls(&found);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["name"], "docs");
    let sent = calls[0].to_string();
    assert!(!sent.contains("sk-live-0123456789abcdef0123"), "{sent}");
    assert!(sent.contains("${vault:"), "{sent}");
    assert_eq!(import_needs(&found), 1);
    let _ = fs::remove_dir_all(&home);
}
