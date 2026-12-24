use super::*;
use crate::jobs_cli::scan_with_flags;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn body(action: &str, list: &[&str], command: &[&str]) -> Result<Value, String> {
    let own: &[&str] = &["--url", "--env", "--header", "--headers-helper"];
    let s = scan_with_flags(&words(list), USAGE, own, &["--replace", "--allow-http"])?;
    request_body(action, &s, &words(command))
}

#[test]
fn a_command_server_carries_its_env_as_vault_references() {
    let b = body(
        "set",
        &[
            "docs",
            "--env",
            "DOCS_TOKEN=${vault:docs-token}",
            "--replace",
        ],
        &["npx", "-y", "docs-server"],
    )
    .unwrap();
    assert_eq!(b["action"], "set");
    assert_eq!(b["server"]["command"], "npx");
    assert_eq!(b["server"]["args"], json!(["-y", "docs-server"]));
    assert_eq!(b["server"]["env"]["DOCS_TOKEN"], "${vault:docs-token}");
    assert_eq!(b["replace"], true);
}

#[test]
fn a_url_server_carries_headers_and_the_card_options() {
    let b = body(
        "set",
        &[
            "web",
            "--url",
            "https://example.com/mcp",
            "--header",
            "Authorization=Bearer ${vault:web}",
            "--reason",
            "docs",
            "--dry-run",
        ],
        &[],
    )
    .unwrap();
    assert_eq!(b["server"]["type"], "http");
    assert_eq!(
        b["server"]["headers"]["Authorization"],
        "Bearer ${vault:web}"
    );
    assert_eq!(b["consent"]["reason"], "docs");
    assert_eq!(b["dryRun"], true);
}

#[test]
fn remove_takes_only_a_name_and_set_needs_a_command_or_url() {
    let b = body("remove", &["docs"], &[]).unwrap();
    assert_eq!(
        b,
        json!({"action": "remove", "name": "docs", "consent": {}})
    );
    assert!(body("set", &["docs"], &[]).is_err());
    assert!(body("set", &["docs", "--url", "https://x.dev"], &["npx"]).is_err());
    assert!(body(
        "set",
        &["docs", "--env", "A=${vault:a}", "--url", "https://x.dev"],
        &[]
    )
    .is_err());
    assert!(body("set", &["docs", "--env", "NOEQUALS"], &["npx"]).is_err());
}

#[test]
fn a_server_row_names_its_vault_entries_and_nothing_else() {
    let line = row_line(
        &json!({"name": "docs", "kind": "stdio", "summary": "npx -y docs",
        "secrets": ["docs-token"]}),
    );
    assert_eq!(line, "docs  stdio  npx -y docs  Vault: docs-token");
}

#[test]
fn json_after_the_double_dash_belongs_to_the_command() {
    let args = words(&["docs", "--reason", "x", "--", "npx", "--json"]);
    let (head, command) = split_command(&args);
    assert_eq!(head, words(&["docs", "--reason", "x"]).as_slice());
    assert_eq!(command, words(&["npx", "--json"]));
    assert!(!contract::wants_json(head));
    let own: &[&str] = &["--url", "--env", "--header", "--headers-helper"];
    let scanned = scan_with_flags(head, USAGE, own, &[]).unwrap();
    let b = request_body("set", &scanned, &command).unwrap();
    assert_eq!(b["server"]["args"], json!(["--json"]));
    let args = words(&["docs", "--json", "--", "npx"]);
    let (head, command) = split_command(&args);
    assert!(contract::wants_json(head));
    assert_eq!(command, words(&["npx"]));
    let args = words(&["docs", "--json"]);
    assert_eq!(split_command(&args), (args.as_slice(), Vec::new()));
}

#[test]
fn agent_mcp_help_from_the_top_prints_both_usages_and_succeeds() {
    for args in [
        words(&["mcp", "--help"]),
        words(&["mcp", "-h"]),
        words(&["mcp", "help"]),
        words(&["mcp", "add", "--help"]),
        words(&["mcp", "remove", "-h"]),
        words(&["mcp", "import", "--help"]),
        words(&["mcp", "list", "--help"]),
        words(&["mcp", "request", "set", "docs", "--help"]),
        words(&["mcp", "servers", "-h"]),
    ] {
        assert!(crate::agent_cli::daemon_mcp(&args), "{args:?}");
        let mut out = Vec::new();
        assert_eq!(run_to(&args[1..], &mut out), contract::OK, "{args:?}");
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text, format!("{}\n", help()), "{args:?}");
        assert!(text.contains("notchling agent mcp add"), "{text}");
        assert!(text.contains("notchling agent mcp import"), "{text}");
        assert!(text.contains("notchling agent mcp request set"), "{text}");
    }
    for args in [
        words(&["mcp", "add", "docs", "--", "npx", "--help"]),
        words(&["mcp", "list"]),
        words(&["endpoint", "--help"]),
        words(&["--help"]),
    ] {
        assert!(!crate::agent_cli::daemon_mcp(&args), "{args:?}");
    }
}

#[test]
fn an_unknown_option_names_only_its_flag_and_hides_any_value() {
    let quiet = "Zq7quietCanaryWord";
    for (arg, shown) in [
        (format!("--env={quiet}"), "--env=***"),
        (format!("--nope={quiet}=x"), "--nope=***"),
        ("--nope".to_string(), "--nope"),
    ] {
        let err = scan(&words(&["docs", &arg]), &["--env"], &[]).unwrap_err();
        assert!(!err.contains(quiet), "{err}");
        assert!(
            err.starts_with(&format!("Unknown option {shown}.")),
            "{err}"
        );
    }
    let err = scan(
        &words(&["docs", "--sk-live-0123456789abcdef0123"]),
        &[],
        &[],
    )
    .unwrap_err();
    assert!(!err.contains("0123456789abcdef"), "{err}");
    let other =
        crate::jobs_cli::scan_with_flags(&words(&["--tool=shell"]), "u", &[], &[]).unwrap_err();
    assert!(other.starts_with("Unknown option --tool=shell."), "{other}");
}

#[test]
fn help_before_the_double_dash_prints_the_usage_and_succeeds() {
    for args in [
        words(&["--help"]),
        words(&["-h"]),
        words(&["help"]),
        words(&["request", "set", "docs", "--help"]),
        words(&["servers", "-h"]),
    ] {
        assert!(asks_for_help(&args), "{args:?}");
        assert_eq!(run(&args), contract::OK, "{args:?}");
    }
    for args in [
        words(&["request", "set", "docs", "--", "npx", "--help"]),
        words(&["request", "set", "help", "--", "npx"]),
        words(&["servers"]),
    ] {
        assert!(!asks_for_help(&args), "{args:?}");
    }
}

#[test]
fn a_url_server_carries_its_headers_command_and_a_command_server_has_none() {
    let b = body(
        "set",
        &[
            "web",
            "--url",
            "https://example.com/mcp",
            "--headers-helper",
            "./token.sh docs",
        ],
        &[],
    )
    .unwrap();
    assert_eq!(b["server"]["headersHelper"], "./token.sh docs");
    let refused = body("set", &["cmd", "--headers-helper", "x"], &["npx"]).unwrap_err();
    assert!(
        refused.starts_with("--headers-helper is for --url servers."),
        "{refused}"
    );
}
