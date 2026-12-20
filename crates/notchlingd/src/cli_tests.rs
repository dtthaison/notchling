use super::*;

fn p(args: &[&str]) -> Result<Command, String> {
    parse(args.iter().map(|s| s.to_string()))
}

#[test]
fn modes_and_clients() {
    assert_eq!(p(&["daemon"]), Ok(Command::Daemon { socket: None }));
    assert_eq!(
        p(&["daemon", "--socket", "/tmp/s.sock"]),
        Ok(Command::Daemon {
            socket: Some("/tmp/s.sock".into())
        })
    );
    assert_eq!(
        p(&["status"]),
        Ok(Command::Status {
            json: false,
            socket: None
        })
    );
    assert_eq!(
        p(&["status", "--json", "--socket", "/tmp/s.sock"]),
        Ok(Command::Status {
            json: true,
            socket: Some("/tmp/s.sock".into())
        })
    );
    assert_eq!(
        p(&["sessions", "--json"]),
        Ok(Command::Sessions {
            json: true,
            socket: None
        })
    );
    assert_eq!(p(&[]), Ok(Command::Help { json: false }));
    assert_eq!(p(&["--version"]), Ok(Command::Version));
}

#[test]
fn providers_parses_and_shows_json_in_the_usage() {
    assert_eq!(p(&["providers"]), Ok(Command::Providers { json: false }));
    assert_eq!(
        p(&["providers", "--json"]),
        Ok(Command::Providers { json: true })
    );
    assert!(p(&["providers", "--socket", "/tmp/s.sock"]).is_err());
    assert!(p(&["providers", "word"]).is_err());
    let line = usage()
        .lines()
        .find(|l| l.trim_start().starts_with("notchling providers "))
        .expect("a usage line for providers");
    assert!(line.contains("[--json]"), "{line}");
}

#[test]
fn accounts_change_words_and_lanes_route_to_accounts_cli() {
    for words in [
        &["accounts", "switch", "acct-2222222222222222"][..],
        &["accounts", "add", "codex"],
        &["accounts", "move-all", "main"],
        &["accounts", "move", "agent-7", "main"],
    ] {
        assert_eq!(
            p(words),
            Ok(Command::Read {
                name: "accounts".into(),
                args: words[1..].iter().map(|s| s.to_string()).collect()
            }),
            "{words:?}"
        );
    }
    assert_eq!(
        p(&["accounts"]),
        Ok(Command::Read {
            name: "accounts".into(),
            args: vec![]
        })
    );
    assert_eq!(
        p(&["lanes", "list", "--json"]),
        Ok(Command::Lanes {
            args: vec!["list".into(), "--json".into()]
        })
    );
    assert_eq!(
        p(&[
            "lanes",
            "switch",
            "lane-4444444444444444",
            "acct-2222222222222222"
        ]),
        Ok(Command::Lanes {
            args: vec![
                "switch".into(),
                "lane-4444444444444444".into(),
                "acct-2222222222222222".into()
            ]
        })
    );
}

#[test]
fn the_hook_takes_a_socket_only() {
    assert_eq!(p(&["hook"]), Ok(Command::Hook { socket: None }));
    assert_eq!(
        p(&["hook", "--socket", "/tmp/s.sock"]),
        Ok(Command::Hook {
            socket: Some("/tmp/s.sock".into())
        })
    );
    assert!(p(&["hook", "--json"]).is_err());
    assert!(usage().contains("notchling hook"));
}

#[test]
fn the_antigravity_sidecar_and_hooks_are_commands_of_their_own() {
    assert_eq!(p(&["agy-sidecar"]), Ok(Command::AgySidecar));
    assert!(p(&["agy-sidecar", "--socket", "/tmp/s.sock"]).is_err());
    assert_eq!(
        p(&["agy-hook", "pre-tool"]),
        Ok(Command::AgyHook {
            event: "pre-tool".into()
        })
    );
    assert_eq!(
        p(&["agy-hook", "pre-invocation"]),
        Ok(Command::AgyHook {
            event: "pre-invocation".into()
        })
    );
    for bad in [
        vec!["agy-hook"],
        vec!["agy-hook", "post-tool"],
        vec!["agy-hook", "pre-tool", "--x"],
    ] {
        assert!(p(&bad).is_err(), "{bad:?}");
    }
    assert!(usage().contains("notchling agy-sidecar"));
    assert!(usage().contains("notchling agy-hook"));
}

#[test]
fn the_gate_flag_is_a_command_of_its_own() {
    assert_eq!(p(&["hook", "--gate"]), Ok(Command::HookGate));
    assert!(p(&["hook", "--gate", "--socket", "/tmp/s.sock"]).is_err());
}

#[test]
fn the_guard_flag_is_a_command_of_its_own() {
    assert_eq!(p(&["hook", "--guard"]), Ok(Command::HookGuard));
    assert!(p(&["hook", "--guard", "--socket", "/tmp/s.sock"]).is_err());
    assert!(p(&["hook", "--socket", "/tmp/s.sock", "--guard"]).is_err());
    assert!(p(&["hook", "--guard", "--fence"]).is_err());
    assert!(usage().contains("notchling hook --guard"));
}

#[test]
fn the_bot_run_flag_is_a_command_of_its_own() {
    assert_eq!(
        p(&["hook", "--bot-run", "run-1"]),
        Ok(Command::HookBot {
            run: "run-1".into(),
            fetch: false,
        })
    );
    assert_eq!(
        p(&["hook", "--bot-fetch", "Personal/assistant"]),
        Ok(Command::HookBot {
            run: "Personal/assistant".into(),
            fetch: true,
        })
    );
    assert!(usage().contains("notchling hook --bot-fetch"));
    assert!(p(&["hook", "--bot-run"]).is_err());
    assert!(p(&["hook", "--bot-run", "run-1", "--socket", "/tmp/s.sock"]).is_err());
    assert!(usage().contains("notchling hook --bot-run"));
}

#[test]
fn the_fence_flag_is_a_command_of_its_own() {
    assert_eq!(p(&["hook", "--fence"]), Ok(Command::HookFence));
    assert!(p(&["hook", "--fence", "--socket", "/tmp/s.sock"]).is_err());
    assert!(p(&["hook", "--socket", "/tmp/s.sock", "--fence"]).is_err());
    assert!(p(&["hook", "--fence", "--fence"]).is_err());
    assert!(usage().contains("notchling hook --fence"));
}

#[test]
fn pages_and_page_take_words() {
    assert_eq!(
        p(&["pages"]),
        Ok(Command::Pages {
            query: String::new(),
            json: false,
            socket: None
        })
    );
    assert_eq!(
        p(&["pages", "cost", "report", "--socket", "/tmp/s.sock"]),
        Ok(Command::Pages {
            query: "cost report".into(),
            json: false,
            socket: Some("/tmp/s.sock".into())
        })
    );
    assert_eq!(
        p(&["page", "https://claude.ai/artifact/AbCdEfGhIjKlMnOpQrStUv"]),
        Ok(Command::Page {
            query: "https://claude.ai/artifact/AbCdEfGhIjKlMnOpQrStUv".into(),
            json: false,
            socket: None
        })
    );
    assert!(p(&["page"]).is_err(), "a page needs something to look for");
    assert_eq!(
        p(&["pages", "--json", "cost"]),
        Ok(Command::Pages {
            query: "cost".into(),
            json: true,
            socket: None
        })
    );
    assert_eq!(
        p(&["page", "x", "--json"]),
        Ok(Command::Page {
            query: "x".into(),
            json: true,
            socket: None
        })
    );
    assert!(
        p(&["page", "--json"]).is_err(),
        "--json is not a search word"
    );
    assert!(p(&["status", "word"]).is_err());
    assert!(usage().contains("notchling page <link|id|words>"));
}

#[test]
fn agent_takes_everything_after_it_as_it_is() {
    assert_eq!(
        p(&["agent", "-p", "hi", "--json", "--help"]),
        Ok(Command::Agent {
            args: vec!["-p".into(), "hi".into(), "--json".into(), "--help".into()]
        })
    );
    assert_eq!(p(&["agent"]), Ok(Command::Agent { args: vec![] }));
}

#[test]
fn delegate_takes_everything_after_it_as_it_is() {
    assert_eq!(
        p(&["delegate", "codex", "--json", "--", "--help", "-x", "--socket"]),
        Ok(Command::Delegate {
            args: ["codex", "--json", "--", "--help", "-x", "--socket"]
                .map(String::from)
                .to_vec()
        })
    );
    assert_eq!(p(&["delegate"]), Ok(Command::Delegate { args: vec![] }));
    assert_eq!(
        p(&["delegate-models", "agy"]),
        Ok(Command::DelegateModels {
            args: vec!["agy".into()]
        })
    );
    assert_eq!(
        p(&["delegate-models", "--json"]),
        Ok(Command::DelegateModels {
            args: vec!["--json".into()]
        })
    );
    assert_eq!(
        p(&["models", "update", "--json"]),
        Ok(Command::Models {
            args: vec!["update".into(), "--json".into()]
        })
    );
    assert_eq!(
        p(&["whats-new", "v2.4.0", "--all", "--json"]),
        Ok(Command::WhatsNew {
            args: ["v2.4.0", "--all", "--json"].map(String::from).to_vec()
        })
    );
    assert_eq!(p(&["whats-new"]), Ok(Command::WhatsNew { args: vec![] }));
    assert_eq!(
        p(&["cost", "setup", "--apply"]),
        Ok(Command::Cost {
            args: vec!["setup".into(), "--apply".into()]
        })
    );
    let text = usage();
    assert!(
        text.contains("notchling delegate <codex|agy|claude>") && text.contains("delegate-models")
    );
}

#[test]
fn the_vault_commands_take_everything_after_them() {
    assert_eq!(
        p(&["secret", "gh,npm", "--", "curl", "--socket", "x"]),
        Ok(Command::Secret {
            args: ["gh,npm", "--", "curl", "--socket", "x"]
                .map(String::from)
                .to_vec()
        })
    );
    assert_eq!(
        p(&["secrets", "api.github.com"]),
        Ok(Command::Secrets {
            args: vec!["api.github.com".into()]
        })
    );
    assert_eq!(
        p(&["secret-request", "gh", "--note", "--odd"]),
        Ok(Command::SecretRequest {
            args: ["gh", "--note", "--odd"].map(String::from).to_vec()
        })
    );
    assert_eq!(
        p(&["secrets", "--json", "github"]),
        Ok(Command::Secrets {
            args: ["--json", "github"].map(String::from).to_vec()
        })
    );
    let text = usage();
    assert!(text.contains("notchling secrets [words]") && text.contains("secret-request <name>"));
}

#[test]
fn service_actions_take_a_dir() {
    assert_eq!(
        p(&["service", "install", "--dir", "/tmp/x"]),
        Ok(Command::Service {
            action: ServiceAction::Install,
            dir: Some("/tmp/x".into())
        })
    );
    assert_eq!(
        p(&["service", "print"]),
        Ok(Command::Service {
            action: ServiceAction::Print,
            dir: None
        })
    );
    assert!(p(&["service"]).is_err());
    assert!(p(&["service", "start"]).is_err());
    assert!(p(&["service", "install", "--socket", "/x"]).is_err());
}

#[test]
fn bad_arguments_are_errors() {
    assert!(p(&["daemon", "--socket"]).is_err());
    assert!(p(&["daemon", "--json"]).is_err());
    assert!(p(&["service", "print", "--json"]).is_err());
    assert!(p(&["fly"]).is_err());
    assert!(p(&["daemon", "--dir", "/x"]).is_err());
}

#[test]
fn every_client_command_shows_json_in_the_usage() {
    let lines: Vec<&str> = usage().lines().collect();
    for command in [
        "status",
        "sessions",
        "pages",
        "page",
        "delegate-models",
        "models",
        "cost",
        "secrets",
    ] {
        let line = lines
            .iter()
            .find(|l| l.trim_start().starts_with(&format!("notchling {command} ")))
            .unwrap_or_else(|| panic!("no usage line for {command}"));
        assert!(line.contains("[--json]"), "{line}");
    }
}

#[test]
fn the_version_line_names_the_binary() {
    assert_eq!(
        version_line_of(None),
        format!("notchling {}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(version_line(), version_line_of(build_id()));
    assert!(usage().contains("service install"));
}

#[test]
fn version_line_names_build_when_set() {
    assert_eq!(
        version_line_of(Some("0a32aaca1234-dirty")),
        format!(
            "notchling {} (0a32aaca1234-dirty)",
            env!("CARGO_PKG_VERSION")
        )
    );
    assert_eq!(
        version_line_of(None),
        format!("notchling {}", env!("CARGO_PKG_VERSION"))
    );
}
