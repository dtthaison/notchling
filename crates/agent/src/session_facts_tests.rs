use super::*;

fn facts(sandbox: bool, network: bool, small: bool) -> Facts {
    Facts {
        sandbox,
        network,
        small,
        ..Facts::default()
    }
}

fn with_servers(servers: &[(&str, ServerState)]) -> Facts {
    Facts {
        mcp: true,
        servers: servers
            .iter()
            .map(|(name, state)| (name.to_string(), state.clone()))
            .collect(),
        ..Facts::default()
    }
}

#[test]
fn the_sandbox_line_says_what_commands_can_reach() {
    assert_eq!(
        lines(&facts(true, false, false)),
        ["Commands run in a sandbox: they write only in the working folder and temporary folders and have no network, not even to a port of this computer, so a local server looks stopped from inside. For a command that needs only the network, call Bash with network: true. For one that needs more, call it with unsandboxed: true and the user is asked."]
    );
    assert_eq!(
        lines(&facts(true, true, false)),
        ["Commands run in a sandbox: they write only in the working folder and temporary folders. For a command that needs more, call Bash with unsandboxed: true and the user is asked."]
    );
    for network in [false, true] {
        let small = lines(&facts(true, network, true));
        let full = lines(&facts(true, network, false));
        assert_eq!(small.len(), 1);
        assert!(small[0].len() < full[0].len());
        assert!(small[0].contains("unsandboxed: true"));
        assert_eq!(small[0].contains("no network"), !network);
        assert_eq!(small[0].contains("with network: true"), !network);
    }
    assert!(lines(&facts(false, false, false)).is_empty());
    assert!(lines(&facts(false, true, true)).is_empty());
}

#[test]
fn each_server_is_named_with_its_state() {
    let text = lines(&with_servers(&[
        ("a", ServerState::Started),
        ("c", ServerState::Failed(Some("HTTP 401".into()))),
        ("b", ServerState::Started),
        ("d", ServerState::Waiting),
        ("e", ServerState::Failed(None)),
    ]));
    assert_eq!(
        text,
        [
            "MCP servers: a, b.",
            "MCP server c didn't start (HTTP 401).",
            "MCP server d waits for the user's approval.",
            "MCP server e didn't start.",
        ]
    );
}

#[test]
fn no_server_at_all_says_how_the_user_adds_one() {
    assert_eq!(
        lines(&with_servers(&[])),
        ["No MCP servers are set up. Don't guess a package: the user adds one in Notchling's settings for this agent or with \"notchling agent mcp add <name> -- <command>\", and \"notchling agent mcp import --from claude\" copies the ones of Claude Code."]
    );
    for silent in [
        Facts {
            small: true,
            ..with_servers(&[("a", ServerState::Started)])
        },
        Facts {
            mcp: false,
            ..with_servers(&[])
        },
    ] {
        assert!(lines(&silent).is_empty());
    }
}

#[test]
fn at_most_twenty_servers_are_named() {
    let names: Vec<String> = (0..23).map(|i| format!("s{i:02}")).collect();
    let servers: Vec<(&str, ServerState)> = names
        .iter()
        .map(|name| (name.as_str(), ServerState::Started))
        .collect();
    let text = lines(&with_servers(&servers));
    assert!(text[0].ends_with("s18, s19."), "{text:?}");
    assert_eq!(text[1], "More MCP servers, not listed here: 3.");
}

#[test]
fn the_context_starts_with_the_folder_and_date() {
    assert_eq!(
        context(Path::new("app"), "2026-01-02", &Facts::default()),
        "Folder: app\nDate: 2026-01-02"
    );
    let text = context(Path::new("app"), "2026-01-02", &facts(true, false, false));
    assert!(
        text.starts_with("Folder: app\nDate: 2026-01-02\nCommands run in a sandbox"),
        "{text}"
    );
}
