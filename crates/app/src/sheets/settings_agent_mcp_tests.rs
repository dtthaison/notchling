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

#[test]
fn a_header_value_with_spaces_stays_whole_and_a_quoted_one_too() {
    let open = parse_add(
        "web https://example.com/mcp Authorization=Bearer ${vault:web} X-Team=vault:team",
    )
    .unwrap();
    assert_eq!(
        open["server"]["headers"]["Authorization"],
        "Bearer ${vault:web}"
    );
    assert_eq!(open["server"]["headers"]["X-Team"], "${vault:team}");
    let quoted =
        parse_add("web https://example.com/mcp \"Authorization=Bearer ${vault:web}\"").unwrap();
    assert_eq!(
        quoted["server"]["headers"]["Authorization"],
        "Bearer ${vault:web}"
    );
    let word = parse_add("web https://example.com/mcp Authorization=Bearer vault:web").unwrap();
    assert_eq!(
        word["server"]["headers"]["Authorization"],
        "Bearer ${vault:web}"
    );
}

#[test]
fn a_word_that_belongs_to_no_header_is_an_error() {
    for text in [
        "web https://example.com/mcp oops",
        "web https://example.com/mcp oops A=vault:a",
        "web https://example.com/mcp \"A=vault:a",
        "docs \"npx -y",
    ] {
        assert_eq!(
            parse_add(text).unwrap_err(),
            t::settings::mcp_bad_text(),
            "{text}"
        );
    }
}

#[derive(Default)]
struct Fake {
    seen: std::sync::Mutex<Vec<String>>,
}

impl crate::actions::Transport for std::sync::Arc<Fake> {
    fn call(&self, op: &str, args: Value) -> Result<Value, notchling_local_api::ClientError> {
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
        let name = args["name"].as_str().unwrap_or_default().to_owned();
        self.seen.lock().unwrap().push(name.clone());
        match name.as_str() {
            "dup" => Err(notchling_local_api::ClientError::Api(
                notchling_local_api::ApiError::bad_request(format!(
                    "MCP server dup {}. Remove it first.",
                    config::EXISTS
                )),
            )),
            "leaky" => Err(notchling_local_api::ClientError::Api(
                notchling_local_api::ApiError::bad_request("a secret never goes in settings"),
            )),
            _ => Ok(json!({"saved": true})),
        }
    }
}

fn fixture_home(tag: &str) -> std::path::PathBuf {
    let home = std::env::temp_dir().join(format!("nl-mcp-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let env = |name: &str| {
        json!({"command": "npx", "args": ["-y", name],
        "env": {"DOCS_TOKEN": "sk-live-0123456789abcdef0123"}})
    };
    let config =
        json!({"mcpServers": {"good": env("good"), "dup": env("dup"), "leaky": env("leaky")}});
    fs::write(home.join(".claude.json"), config.to_string()).unwrap();
    home
}

#[test]
fn an_import_skips_a_refused_server_keeps_going_and_counts_needs_of_added_ones_only() {
    let home = fixture_home("import-found");
    let found = import::read(Source::Claude, &home, None);
    assert_eq!(found.found.len(), 3);
    let fake = std::sync::Arc::new(Fake::default());
    let actions = Actions::over(Box::new(fake.clone()));
    actions.refresh();
    let done = import_found(&actions, &found);
    assert_eq!(done.added, 1);
    assert_eq!(done.kept, 1);
    assert_eq!(done.skipped, ["leaky"]);
    assert_eq!(done.needs, 1);
    assert_eq!(fake.seen.lock().unwrap().len(), 3);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn the_import_words_report_what_was_added_kept_and_left_out() {
    let home = fixture_home("import-words");
    let fake = std::sync::Arc::new(Fake::default());
    let actions = Actions::over(Box::new(fake));
    actions.refresh();
    let text = import_claude(&actions, &home).unwrap();
    assert!(
        text.starts_with(&t::settings::mcp_imported("1", "1", "1")),
        "{text}"
    );
    assert!(
        text.ends_with(&t::settings::mcp_import_skipped("leaky")),
        "{text}"
    );
    let empty = std::env::temp_dir().join(format!("nl-mcp-empty-{}", std::process::id()));
    fs::create_dir_all(&empty).unwrap();
    assert_eq!(
        import_claude(&actions, &empty).unwrap(),
        t::settings::mcp_import_none()
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&empty);
}
