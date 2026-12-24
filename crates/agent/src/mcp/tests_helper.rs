use super::config::{self, Origin, Server};
use super::gate::{self, Refused};
use super::import::{self, Source};
use serde_json::{json, Value};
use std::path::Path;

const TOKEN: &str = "sk-ant-api03-abcdefghijklmnopqrstuvwx";
const PASSWORD: &str = "hunter2hunter2";

fn body(server: Value) -> Result<Server, Refused> {
    gate::checked("docs", &server)
}

fn helped(command: &str) -> Value {
    json!({"type": "http", "url": "https://m.test/mcp", "headersHelper": command})
}

#[test]
fn a_headers_command_is_part_of_the_server_the_user_approves() {
    let server = body(helped("  ./token.sh docs ")).unwrap();
    assert_eq!(server.helper(), Some("./token.sh docs"));
    assert_eq!(server.to_json()["headersHelper"], "./token.sh docs");
    assert_eq!(server.masked_json()["headersHelper"], "./token.sh docs");
    assert!(server
        .describe()
        .contains("headers command: ./token.sh docs"));
    let other = body(helped("./token.sh other")).unwrap();
    assert_ne!(server.hash(), other.hash());
    let plain = Server::http("docs", "https://m.test/mcp");
    assert_ne!(server.hash(), plain.hash());
    let mut null = helped("x");
    null["headersHelper"] = Value::Null;
    for none in [helped(""), helped("  "), null] {
        assert_eq!(body(none).unwrap(), plain);
    }
    let stdio = json!({"command": "npx", "headersHelper": 5});
    assert_eq!(body(stdio).unwrap().helper(), None);
}

#[test]
fn a_headers_command_that_isnt_one_or_holds_a_secret_is_refused() {
    let long = "x ".repeat(2049);
    for value in [json!(5), json!(["a"]), json!(long), json!("a\u{0}b")] {
        let mut server = helped("x");
        server["headersHelper"] = value;
        assert_eq!(
            body(server).unwrap_err(),
            Refused::Bad("headersHelper must be a command".into())
        );
    }
    let message = "headersHelper can't hold a Vault reference; use headers for that";
    assert_eq!(
        body(helped("echo ${vault:docs}")).unwrap_err(),
        Refused::Bad(message.into())
    );
    for command in [
        format!("echo {TOKEN}"),
        format!("./give.sh --token {PASSWORD}"),
    ] {
        assert_eq!(body(helped(&command)).unwrap_err(), Refused::Secret);
        let server = config::parse_server("docs", &helped(&command), Origin::Home).unwrap();
        assert!(server.credential_warning().is_some(), "{command}");
        for shown in [server.masked_json().to_string(), server.describe()] {
            assert!(
                !shown.contains(TOKEN) && !shown.contains(PASSWORD),
                "{shown}"
            );
        }
    }
}

fn web(helper: &str) -> Value {
    json!({"type": "http", "url": "https://m.test/mcp", "headersHelper": helper})
}

fn anchored(folder: &Path, command: &str) -> Option<String> {
    Some(format!("cd '{}' && {command}", folder.display()))
}

#[test]
fn an_import_keeps_a_headers_command_and_names_what_it_leaves_out() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("user");
    let project = dir.path().join("project");
    std::fs::create_dir_all(&user).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    let mut extra = web("/usr/local/bin/token");
    extra["timeout"] = json!(5);
    extra["oauth"] = json!({"clientId": "x"});
    let mine = json!({
        "mcpServers": {
            "own": web("bin/token.sh --org a"),
            "extra": extra,
            "local": {"command": "npx", "headersHelper": "x"},
            "bare": web("token-helper a/b"),
        },
        "projects": {project.display().to_string(): {"mcpServers": {
            "mine": web("./mine.sh"),
        }}},
    });
    std::fs::write(user.join(".claude.json"), mine.to_string()).unwrap();
    let shared = json!({"mcpServers": {"shared": web("scripts/shared.sh")}});
    std::fs::write(project.join(".mcp.json"), shared.to_string()).unwrap();
    let found = import::read(Source::Claude, &user, Some(&project));
    let helper = |name: &str| {
        let item = found.found.iter().find(|f| f.server.name == name).unwrap();
        item.server.helper().map(str::to_string)
    };
    assert_eq!(
        helper("own"),
        anchored(&user.join(".claude"), "bin/token.sh --org a")
    );
    assert_eq!(helper("mine"), anchored(&project, "./mine.sh"));
    assert_eq!(helper("shared"), anchored(&project, "scripts/shared.sh"));
    assert_eq!(helper("extra").as_deref(), Some("/usr/local/bin/token"));
    assert_eq!(helper("bare").as_deref(), Some("token-helper a/b"));
    assert_eq!(helper("local"), None);
    assert_eq!(
        found.warnings,
        [
            "MCP server extra: Notchling Agent doesn't use these settings: oauth, timeout.",
            "MCP server local: Notchling Agent doesn't use these settings: headersHelper.",
        ]
    );
}

#[test]
fn a_codex_import_names_what_it_leaves_out_and_says_nothing_otherwise() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".codex")).unwrap();
    let config = [
        "[mcp_servers.a]",
        "url = \"https://m.test/a\"",
        "startup_timeout_sec = 5",
        "[mcp_servers.b]",
        "command = \"npx\"",
        "args = [\"-y\"]",
    ]
    .join("\n");
    std::fs::write(dir.path().join(".codex").join("config.toml"), config).unwrap();
    let found = import::read(Source::Codex, dir.path(), None);
    assert_eq!(found.found.len(), 2);
    assert_eq!(
        found.warnings,
        ["MCP server a: Notchling Agent doesn't use these settings: startup_timeout_sec."]
    );
}
