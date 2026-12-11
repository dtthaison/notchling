use super::*;
use crate::jobs_cli::scan;

fn call(args: &[&str]) -> Result<(&'static str, serde_json::Value), String> {
    let raw: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    match plan(&scan(&raw, USAGE, &OWN).unwrap())? {
        Plan::Call(op, args) => Ok((op, args)),
        Plan::Card(op, _) => panic!("{op} is a card"),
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
fn create_link_and_forget_are_not_commands() {
    for words in [&["app", "create"][..], &["app", "use"], &["app", "forget"]] {
        assert!(call(words).is_err());
    }
}
