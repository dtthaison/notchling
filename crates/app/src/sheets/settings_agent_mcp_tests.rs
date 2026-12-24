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
    for text in [
        "web https://example.com/mcp \"Authorization=Bearer vault:web\"",
        "web https://example.com/mcp Authorization=\"Bearer vault:web\"",
    ] {
        let quoted = parse_add(text).unwrap();
        assert_eq!(
            quoted["server"]["headers"]["Authorization"], "Bearer ${vault:web}",
            "{text}"
        );
    }
    let env = parse_add("docs \"AUTH=vault:a vault:b\" npx").unwrap();
    assert_eq!(env["server"]["env"]["AUTH"], "${vault:a} ${vault:b}");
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

use notchling_local_api::{ApiError, ClientError};

#[derive(Default)]
struct Fake {
    seen: std::sync::Mutex<Vec<String>>,
}

fn daemon_gate(args: &Value) -> Result<Value, ClientError> {
    let name = args["name"].as_str().unwrap_or_default();
    match gate::checked(name, &args["server"]) {
        Ok(_) => Ok(json!({"saved": true})),
        Err(Refused::Secret) => Err(ClientError::Api(
            ApiError::bad_request(gate::SECRET).with_reason("secret"),
        )),
        Err(Refused::Bad(message)) => Err(ClientError::Api(ApiError::bad_request(message))),
    }
}

impl crate::actions::Transport for std::sync::Arc<Fake> {
    fn call(&self, op: &str, args: Value) -> Result<Value, ClientError> {
        if op == "daemon.status" {
            return Ok(json!({"acting": true}));
        }
        self.seen.lock().unwrap().push(args.to_string());
        match args["name"].as_str().unwrap_or_default() {
            "dup" => Err(ClientError::Api(
                ApiError::bad_request("MCP server dup already exists. Remove it first.")
                    .with_reason("exists"),
            )),
            "leaky" => Err(ClientError::Api(
                ApiError::bad_request(gate::SECRET).with_reason("secret"),
            )),
            "down" => Err(ClientError::Timeout),
            "odd" => Err(ClientError::Api(ApiError::bad_request(
                "a secret-free daemon error",
            ))),
            _ => daemon_gate(&args),
        }
    }
}

fn fixture_home(tag: &str, names: &[&str]) -> std::path::PathBuf {
    let home = std::env::temp_dir().join(format!("nl-mcp-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let servers: Map<String, Value> = names
        .iter()
        .map(|name| {
            let server = json!({"command": "npx", "args": ["-y", name],
                "env": {"DOCS_TOKEN": "sk-live-0123456789abcdef0123"}});
            (name.to_string(), server)
        })
        .collect();
    let config = json!({ "mcpServers": servers });
    fs::write(home.join(".claude.json"), config.to_string()).unwrap();
    home
}

fn acting(fake: &std::sync::Arc<Fake>) -> Actions {
    let actions = Actions::over(Box::new(fake.clone()));
    actions.refresh();
    actions
}

#[test]
fn an_import_skips_a_refused_server_keeps_going_and_counts_needs_of_added_ones_only() {
    let home = fixture_home("import-found", &["good", "dup", "leaky"]);
    let found = import::read(Source::Claude, &home, None);
    assert_eq!(found.found.len(), 3);
    let fake = std::sync::Arc::new(Fake::default());
    let done = import_found(&acting(&fake), &found).unwrap();
    assert_eq!(done.added, 1);
    assert_eq!(done.kept, 1);
    assert_eq!(done.skipped, ["leaky"]);
    assert_eq!(done.needs, 1);
    assert_eq!(fake.seen.lock().unwrap().len(), 3);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn an_import_stops_on_a_daemon_or_transport_error_instead_of_calling_it_a_secret() {
    for name in ["down", "odd"] {
        let home = fixture_home(&format!("import-{name}"), &[name]);
        let found = import::read(Source::Claude, &home, None);
        let fake = std::sync::Arc::new(Fake::default());
        let actions = acting(&fake);
        let err = import_found(&actions, &found).unwrap_err();
        assert!(!err.is_empty(), "{name}");
        assert_ne!(err, gate::SECRET, "{name}");
        let text = import_claude(&actions, &home);
        assert!(text.is_err(), "{name}: {text:?}");
        let _ = fs::remove_dir_all(&home);
    }
    let detached = Actions::fixed(crate::acting::Acting::Detached);
    let home = fixture_home("import-detached", &["good"]);
    assert!(import_claude(&detached, &home).is_err());
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn the_import_words_report_what_was_added_kept_and_left_out() {
    let home = fixture_home("import-words", &["good", "dup", "leaky"]);
    let fake = std::sync::Arc::new(Fake::default());
    let actions = acting(&fake);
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

const CANARY: &str = "sk-live-CANARY0123456789abcdef";

#[test]
fn a_canary_typed_anywhere_is_refused_by_the_parse_and_never_shown() {
    for text in [
        format!("docs MY_VAR={CANARY} npx -y docs"),
        format!("docs DOCS_TOKEN={CANARY} npx"),
        format!("docs npx --token {CANARY}"),
        format!("docs npx --token={CANARY}"),
        format!("docs {CANARY}"),
        format!("{CANARY} npx"),
        format!("web https://example.com/mcp?api_key={CANARY}"),
        format!("web https://user:{CANARY}@example.com/mcp"),
        format!("web https://example.com/mcp Authorization=Bearer {CANARY}"),
        format!("web https://example.com/mcp \"X-Custom=vault:web {CANARY}\""),
        format!("docs \"A=${{vault:a {CANARY}\" npx"),
        format!("docs A=vault:{CANARY} npx"),
        format!("docs \"A=${{vault:a:{CANARY}}}\" npx"),
    ] {
        let err = parse_add(&text).unwrap_err();
        assert_eq!(err, t::settings::mcp_secret(), "{text}");
        assert!(!err.contains(CANARY), "{err}");
    }
}

#[test]
fn a_canary_in_claude_code_never_reaches_the_daemon_or_the_import_words() {
    let home = std::env::temp_dir().join(format!("nl-mcp-canary-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    let config = json!({"mcpServers": {
        "argtok": {"command": "npx", "args": ["--token", CANARY]},
        "urlkey": {"type": "http", "url": format!("https://e.test/mcp?api_key={CANARY}")},
        "cmd": {"command": CANARY},
        CANARY: {"command": "npx"},
        "envtok": {"command": "npx", "env": {"MY_VAR": CANARY}},
        "hdr": {"type": "http", "url": "https://e.test/mcp",
            "headers": {"X-Custom": format!("Bearer {CANARY}")}},
        "broken": {"command": "npx", "env": {"K": format!("${{vault:a {CANARY}")}}
    }});
    fs::write(home.join(".claude.json"), config.to_string()).unwrap();
    let fake = std::sync::Arc::new(Fake::default());
    let actions = acting(&fake);
    let found = import::read(Source::Claude, &home, None);
    let done = import_found(&actions, &found).unwrap();
    assert_eq!(done.added, 2, "{done:?}");
    assert_eq!(done.skipped.len(), 4, "{done:?}");
    let text = import_claude(&actions, &home).unwrap();
    assert!(!text.contains(CANARY), "{text}");
    assert!(!format!("{done:?}").contains(CANARY));
    for sent in fake.seen.lock().unwrap().iter() {
        assert!(!sent.contains(CANARY), "{sent}");
    }
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn a_headers_command_after_an_address_is_the_helper_not_a_header() {
    let args = parse_add(
        "web https://example.com/mcp X-Team=one headersHelper=\"./token.sh a=b\" X-App=two",
    )
    .unwrap();
    assert_eq!(args["server"]["headersHelper"], "./token.sh a=b");
    assert_eq!(
        args["server"]["headers"],
        json!({"X-Team": "one", "X-App": "two"})
    );
    for text in [
        "web https://example.com/mcp headersHelper=./token.sh docs",
        "web https://example.com/mcp headersHelper=a headersHelper=b",
    ] {
        assert_eq!(parse_add(text).unwrap_err(), t::settings::mcp_bad_text());
    }
}
