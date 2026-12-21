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
fn the_set_carries_the_repo_and_the_folder_with_the_other_values() {
    assert_eq!(
        call(&[
            "set",
            "p",
            "--repo",
            "octo/hello",
            "--root",
            "/work/p",
            "--priority",
            "low"
        ])
        .unwrap(),
        (
            ops::PROJECTS_SET,
            json!({"project": "p", "priority": "low", "repo": "octo/hello", "root": "/work/p"})
        )
    );
}

#[test]
fn only_a_repo_and_a_folder_open_a_card_not_the_app_op() {
    let raw: Vec<String> = [
        "set",
        "p",
        "--repo",
        "octo/hello",
        "--root",
        "/work/p",
        "--dry-run",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let Plan::Card(op, body) = plan(&scan(&raw, USAGE, &OWN).unwrap()).unwrap() else {
        panic!("not a card")
    };
    assert_eq!(op, ops::BOTS_PROPOSE);
    assert_eq!(body["project"], "p");
    assert_eq!(body["repo"], "octo/hello");
    assert_eq!(body["root"], "/work/p");
    assert_eq!(body["dryRun"], true);
}

#[test]
fn a_paused_value_must_be_true_or_false() {
    let e = call(&["set", "p", "--paused", "maybe"]).unwrap_err();
    assert!(e.contains("true or false"), "{e}");
    assert_eq!(call(&["nothing"]).unwrap_err(), USAGE);
}

fn card(args: &[&str]) -> Result<(&'static str, serde_json::Value), String> {
    let raw: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    match plan(&scan(&raw, USAGE, &OWN)?)? {
        Plan::Card(op, body) => Ok((op, body)),
        Plan::Call(op, _) => panic!("{op} is a call"),
    }
}

#[test]
fn the_rules_read_maps_to_its_op() {
    assert_eq!(
        call(&["rules", "site"]).unwrap(),
        (ops::PROJECTS_RULES, json!({"project": "site"}))
    );
}

#[test]
fn a_rule_is_set_by_its_word_or_number_through_a_request() {
    let (op, body) = card(&[
        "rules",
        "set",
        "site",
        "2",
        "on",
        "--reason",
        "review it",
        "--key",
        "k1",
        "--dry-run",
    ])
    .unwrap();
    assert_eq!(op, ops::PROJECTS_RULES_REQUEST_SET);
    assert_eq!(body["project"], "site");
    assert_eq!(body["rule"], "person");
    assert_eq!(body["on"], true);
    assert_eq!(body["consent"]["reason"], "review it");
    assert_eq!(body["consent"]["key"], "k1");
    assert_eq!(body["dryRun"], true);
    let (_, body) = card(&["rules", "set", "/work/site", "corrections", "off"]).unwrap();
    assert_eq!(body["rule"], "corrections");
    assert_eq!(body["on"], false);
    assert!(body.get("dryRun").is_none());
}

#[test]
fn unknown_rules_bad_values_and_the_hard_rule_are_refused() {
    let e = card(&["rules", "set", "site", "speed", "on"]).unwrap_err();
    assert!(e.contains("There is no rule speed"), "{e}");
    let e = card(&["rules", "set", "site", "proven", "maybe"]).unwrap_err();
    assert!(e.contains("on or off"), "{e}");
    for hard in ["merge", "deploy", "0"] {
        let e = card(&["rules", "set", "site", hard, "off"]).unwrap_err();
        assert!(e.contains("no switch"), "{hard}: {e}");
    }
}

#[test]
fn the_autonomy_read_maps_to_its_op_with_or_without_a_project() {
    assert_eq!(
        call(&["autonomy"]).unwrap(),
        (ops::PROJECTS_AUTONOMY, json!({}))
    );
    assert_eq!(
        call(&["autonomy", "--project", "octo/hello", "--json"]).unwrap(),
        (ops::PROJECTS_AUTONOMY, json!({"project": "octo/hello"}))
    );
}

#[test]
fn an_autonomy_level_is_set_through_a_request() {
    let (op, body) = card(&[
        "autonomy",
        "Tiered",
        "--project",
        "octo/hello",
        "--reason",
        "the evidence is in",
        "--key",
        "k1",
        "--dry-run",
    ])
    .unwrap();
    assert_eq!(op, ops::PROJECTS_AUTONOMY_REQUEST_SET);
    assert_eq!(body["project"], "octo/hello");
    assert_eq!(body["level"], "tiered");
    assert_eq!(body["consent"]["reason"], "the evidence is in");
    assert_eq!(body["consent"]["key"], "k1");
    assert_eq!(body["dryRun"], true);
    let (_, body) = card(&["autonomy", "ask"]).unwrap();
    assert_eq!(body["level"], "ask");
    assert!(body.get("project").is_none());
    assert!(body.get("dryRun").is_none());
}

#[test]
fn an_unknown_autonomy_level_is_refused() {
    let e = card(&["autonomy", "auto"]).unwrap_err();
    assert!(e.contains("ask, tiered or full"), "{e}");
}

#[test]
fn the_command_parses_to_the_project_command() {
    assert_eq!(
        crate::cli::parse(["project".to_string(), "list".to_string()]),
        Ok(crate::cli::Command::Run {
            name: "project",
            args: vec!["list".to_string()]
        })
    );
}
