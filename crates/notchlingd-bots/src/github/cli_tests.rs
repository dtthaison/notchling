use super::*;
use crate::jobs_cli::{scan, scan_with_flags};

fn call(args: &[&str]) -> Result<(&'static str, serde_json::Value), String> {
    let raw: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    match plan(&scan(&raw, USAGE, &OWN).unwrap())? {
        Plan::Call(op, args) => Ok((op, args)),
        Plan::Card(op, body) => Ok((op, body)),
    }
}

#[test]
fn the_reads_and_the_check_map_to_their_ops() {
    assert_eq!(call(&["app"]).unwrap(), (ops::GITHUB_APP_GET, json!({})));
    assert_eq!(
        call(&["app", "check", "--org", "work"]).unwrap(),
        (ops::GITHUB_APP_CHECK, json!({"org": "work"}))
    );
    assert_eq!(
        call(&["permissions"]).unwrap(),
        (ops::GITHUB_PERMISSIONS, json!({}))
    );
}

#[test]
fn poll_maps_to_the_poll_now_op_with_its_project() {
    assert_eq!(call(&["poll"]).unwrap(), (ops::GITHUB_POLL_NOW, json!({})));
    assert_eq!(
        call(&["poll", "--project", "notchling"]).unwrap(),
        (ops::GITHUB_POLL_NOW, json!({"project": "notchling"}))
    );
}

#[test]
fn create_link_and_forget_are_not_commands() {
    for words in [&["app", "create"][..], &["app", "use"], &["app", "forget"]] {
        assert!(call(words).is_err());
    }
}

#[test]
fn a_request_is_a_card_for_the_user() {
    let (op, body) = call(&[
        "app",
        "request",
        "create",
        "--features",
        "verifier",
        "--org",
        "work",
    ])
    .unwrap();
    assert_eq!(op, ops::GITHUB_APP_REQUEST);
    assert_eq!(body["action"], "create");
    assert_eq!(body["args"], json!({"org": "work", "features": "verifier"}));
    let (_, gone) = call(&["app", "request", "forget", "--vault-key", "remove"]).unwrap();
    assert_eq!(gone["args"]["keepKey"], false);
    assert!(call(&["app", "request", "link", "--vault-key", "remove"]).is_err());
    assert!(call(&["app", "request", "delete"]).is_err());
}

fn flagged(args: &[&str]) -> Result<(&'static str, serde_json::Value), String> {
    let raw: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    match plan(&scan_with_flags(&raw, USAGE, &OWN, &FLAGS).unwrap())? {
        Plan::Call(op, args) => Ok((op, args)),
        Plan::Card(op, body) => Ok((op, body)),
    }
}

#[test]
fn repos_and_grants_are_reads_with_the_organization() {
    assert_eq!(
        call(&["repos", "--org", "work"]).unwrap(),
        (ops::GITHUB_REPOS, json!({"org": "work"}))
    );
    assert_eq!(call(&["grants"]).unwrap(), (ops::GITHUB_GRANTS, json!({})));
}

#[test]
fn enable_is_a_card_with_the_repo_the_bot_and_off() {
    let (op, body) = flagged(&["enable", "octo/hello", "--bot", "reviewer"]).unwrap();
    assert_eq!(op, ops::GITHUB_ENABLE);
    assert_eq!(body["repo"], "octo/hello");
    assert_eq!(body["bot"], "reviewer");
    assert!(body.get("off").is_none());
    let (_, off) = flagged(&[
        "enable",
        "octo/hello",
        "--bot",
        "verifier",
        "--off",
        "--dry-run",
    ])
    .unwrap();
    assert_eq!(off["off"], true);
    assert_eq!(off["dryRun"], true);
    assert!(flagged(&["enable", "octo/hello"]).is_err());
    assert!(flagged(&["enable", "octo/hello", "--bot", "builder"]).is_err());
    assert!(flagged(&["enable", "--bot", "reviewer"]).is_err());
}

#[test]
fn the_six_switches_read_set_off_and_ask_for_on() {
    assert_eq!(
        call(&["permissions", "octo/hello"]).unwrap(),
        (
            ops::DELIVERY_PERMISSION_LIST,
            json!({"project": "octo/hello"})
        )
    );
    assert_eq!(
        call(&["permission", "octo/hello", "pr", "off"]).unwrap(),
        (
            ops::DELIVERY_PERMISSION_OFF,
            json!({"project": "octo/hello", "name": "pr"})
        )
    );
    let (op, body) = call(&["permission", "octo/hello", "merge", "on", "--reason", "go"]).unwrap();
    assert_eq!(op, ops::DELIVERY_PERMISSION_ASK);
    assert_eq!(body["name"], "merge");
    assert_eq!(body["project"], "octo/hello");
    assert!(call(&["permission", "octo/hello", "pr", "maybe"]).is_err());
}
