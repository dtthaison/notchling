use super::*;
use crate::tools::codex::plan::{turn_spec, Pick, Turn};
use std::path::Path;

fn spec(chrome: bool, session: Option<&str>) -> Vec<String> {
    turn_spec(
        Path::new("codex"),
        &Turn {
            prompt: "hi",
            session,
            folder: "work",
            pick: &Pick::default(),
            network: false,
            chrome,
            codex_home: None,
        },
        None,
    )
    .args
}

#[test]
fn the_overrides_pin_the_server_version() {
    assert_eq!(VERSION, "1.15.0");
    assert_eq!(
        overrides(),
        vec![
            "-c",
            "mcp_servers.notchling_chrome.command=\"npx\"",
            "-c",
            "mcp_servers.notchling_chrome.args=[\"-y\",\"chrome-devtools-mcp@1.15.0\"]",
        ]
    );
}

#[test]
fn a_chrome_turn_adds_the_server_before_the_prompt() {
    let args = spec(true, None);
    assert_eq!(args[0], "exec");
    assert!(args.contains(&"mcp_servers.notchling_chrome.command=\"npx\"".to_string()));
    assert_eq!(args.last().map(String::as_str), Some("hi"));
}

#[test]
fn a_resumed_chrome_turn_keeps_resume_first() {
    let args = spec(true, Some("abc"));
    assert_eq!(&args[..2], ["exec", "resume"]);
    assert!(args
        .iter()
        .any(|a| a.contains("chrome-devtools-mcp@1.15.0")));
}

#[test]
fn a_turn_without_chrome_adds_nothing() {
    assert!(!spec(false, None)
        .iter()
        .any(|a| a.contains("notchling_chrome")));
}
