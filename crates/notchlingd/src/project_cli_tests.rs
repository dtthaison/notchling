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
fn the_reads_and_the_set_map_to_their_ops() {
    assert_eq!(call(&["list"]).unwrap(), (ops::PROJECTS_LIST, json!({})));
    assert_eq!(
        call(&["show", "p"]).unwrap(),
        (ops::PROJECTS_GET, json!({"project": "p"}))
    );
    assert_eq!(
        call(&[
            "set",
            "p",
            "--priority",
            "low",
            "--level",
            "watch",
            "--paused",
            "true"
        ])
        .unwrap(),
        (
            ops::PROJECTS_SET,
            json!({"project": "p", "priority": "low", "level": "watch", "paused": true})
        )
    );
}

#[test]
fn the_set_carries_the_repo_and_the_folder() {
    assert_eq!(
        call(&["set", "p", "--repo", "octo/hello", "--root", "/work/p"]).unwrap(),
        (
            ops::PROJECTS_SET,
            json!({"project": "p", "repo": "octo/hello", "root": "/work/p"})
        )
    );
}

#[test]
fn a_paused_value_must_be_true_or_false() {
    let e = call(&["set", "p", "--paused", "maybe"]).unwrap_err();
    assert!(e.contains("true or false"), "{e}");
    assert_eq!(call(&["nothing"]).unwrap_err(), USAGE);
}

#[test]
fn the_command_parses_to_the_project_command() {
    assert_eq!(
        crate::cli::parse(["project".to_string(), "list".to_string()]),
        Ok(crate::cli::Command::Project {
            args: vec!["list".to_string()]
        })
    );
}
