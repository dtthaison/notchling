use super::*;

fn p(args: &[&str]) -> Result<Command, String> {
    parse(args.iter().map(|s| s.to_string()))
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
        Ok(Command::Run {
            name: "lanes",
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
        Ok(Command::Run {
            name: "lanes",
            args: vec![
                "switch".into(),
                "lane-4444444444444444".into(),
                "acct-2222222222222222".into()
            ]
        })
    );
}

#[test]
fn agent_takes_everything_after_it_as_it_is() {
    assert_eq!(
        p(&["agent", "-p", "hi", "--json", "--help"]),
        Ok(Command::Run {
            name: "agent",
            args: vec!["-p".into(), "hi".into(), "--json".into(), "--help".into()]
        })
    );
    assert_eq!(
        p(&["agent"]),
        Ok(Command::Run {
            name: "agent",
            args: vec![]
        })
    );
}

#[test]
fn delegate_takes_everything_after_it_as_it_is() {
    assert_eq!(
        p(&["delegate", "codex", "--json", "--", "--help", "-x", "--socket"]),
        Ok(Command::Run {
            name: "delegate",
            args: ["codex", "--json", "--", "--help", "-x", "--socket"]
                .map(String::from)
                .to_vec()
        })
    );
    assert_eq!(
        p(&["delegate"]),
        Ok(Command::Run {
            name: "delegate",
            args: vec![]
        })
    );
    assert_eq!(
        p(&["delegate-models", "agy"]),
        Ok(Command::Run {
            name: "delegate-models",
            args: vec!["agy".into()]
        })
    );
    assert_eq!(
        p(&["delegate-models", "--json"]),
        Ok(Command::Run {
            name: "delegate-models",
            args: vec!["--json".into()]
        })
    );
    assert_eq!(
        p(&["models", "update", "--json"]),
        Ok(Command::Run {
            name: "models",
            args: vec!["update".into(), "--json".into()]
        })
    );
    assert_eq!(
        p(&["whats-new", "v2.4.0", "--all", "--json"]),
        Ok(Command::Run {
            name: "whats-new",
            args: ["v2.4.0", "--all", "--json"].map(String::from).to_vec()
        })
    );
    assert_eq!(
        p(&["whats-new"]),
        Ok(Command::Run {
            name: "whats-new",
            args: vec![]
        })
    );
    assert_eq!(
        p(&["cost", "setup", "--apply"]),
        Ok(Command::Run {
            name: "cost",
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
        Ok(Command::Run {
            name: "secret",
            args: ["gh,npm", "--", "curl", "--socket", "x"]
                .map(String::from)
                .to_vec()
        })
    );
    assert_eq!(
        p(&["secrets", "api.github.com"]),
        Ok(Command::Run {
            name: "secrets",
            args: vec!["api.github.com".into()]
        })
    );
    assert_eq!(
        p(&["secret-request", "gh", "--note", "--odd"]),
        Ok(Command::Run {
            name: "secret-request",
            args: ["gh", "--note", "--odd"].map(String::from).to_vec()
        })
    );
    assert_eq!(
        p(&["secrets", "--json", "github"]),
        Ok(Command::Run {
            name: "secrets",
            args: ["--json", "github"].map(String::from).to_vec()
        })
    );
    let text = usage();
    assert!(text.contains("notchling secrets [words]") && text.contains("secret-request <name>"));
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

#[test]
fn release_takes_everything_after_it_as_it_is() {
    assert_eq!(
        p(&["release", "switch", "on", "--json"]),
        Ok(Command::Run {
            name: "release",
            args: vec!["switch".into(), "on".into(), "--json".into()]
        })
    );
}
