use super::*;
use crate::bots_cli::{own, plan, FLAGS};
use crate::jobs_cli::scan_with_flags;

fn card(args: &[&str]) -> Result<(&'static str, Value), String> {
    let raw: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let scanned = scan_with_flags(&raw, USAGE, &own(), FLAGS)?;
    match plan(&scanned)? {
        Plan::Card(op, body) => Ok((op, body)),
        Plan::Call(op, _) => panic!("{op} is a call"),
    }
}

#[test]
fn a_grant_with_no_options_leaves_every_power_to_the_default() {
    let (op, body) = card(&["grant", "builder", "--project", "p"]).unwrap();
    assert_eq!(op, ops::BOTS_GRANT_REQUEST);
    assert_eq!(body["bot"], "builder");
    assert_eq!(body["project"], "p");
    assert_eq!(body["powers"], json!({}));
    assert!(body["consent"].is_object());
}

#[test]
fn a_grant_names_its_publish_actions_and_can_drop_the_checks() {
    let (_, body) = card(&[
        "grant",
        "builder",
        "--project",
        "p",
        "--publish",
        " push, draft_pr,,push ",
        "--no-checks",
        "--dry-run",
    ])
    .unwrap();
    assert_eq!(
        body["powers"],
        json!({"publish": ["push", "draft_pr", "push"], "checks": false})
    );
    assert_eq!(body["dryRun"], true);
}

#[test]
fn a_grant_needs_a_project_and_a_real_publish_list() {
    assert!(card(&["grant", "builder"])
        .unwrap_err()
        .contains("--project"));
    assert!(
        card(&["grant", "builder", "--project", "p", "--publish", " , "])
            .unwrap_err()
            .contains("--publish")
    );
}

#[test]
fn the_shortcut_turns_on_and_off_through_projects_set() {
    for (word, on) in [("on", true), ("off", false)] {
        let (op, body) = card(&["shortcut", word, "--project", "p", "--reason", "small"]).unwrap();
        assert_eq!(op, ops::PROJECTS_SET);
        assert_eq!(body["planShortcut"], on);
        assert_eq!(body["consent"]["reason"], "small");
        assert!(body.get("dryRun").is_none());
    }
    assert!(card(&["shortcut", "on"]).unwrap_err().contains("--project"));
    assert!(card(&["shortcut", "maybe", "--project", "p"]).is_err());
}

#[test]
fn renew_asks_on_a_card_for_one_bot_of_a_project() {
    let (op, body) = card(&["renew", "verifier", "--project", "p"]).unwrap();
    assert_eq!(op, ops::BOTS_RENEW_REQUEST);
    assert_eq!(body["bot"], "verifier");
    assert_eq!(body["project"], "p");
    assert!(body["consent"].is_object());
    assert!(card(&["renew", "verifier"])
        .unwrap_err()
        .contains("--project"));
    let renew = json!({"request": {"op": ops::BOTS_RENEW_REQUEST}});
    assert!(done_line(&renew).unwrap().contains("renewed"));
}

#[test]
fn the_done_line_names_what_the_user_allowed() {
    let grant = json!({"request": {"op": ops::BOTS_GRANT_REQUEST}});
    assert!(done_line(&grant).unwrap().contains("Builder"));
    let shortcut = json!({"request": {"op": ops::PROJECTS_SET}});
    assert!(done_line(&shortcut).unwrap().contains("shortcut"));
    assert!(done_line(&json!({"request": {"op": ops::BOTS_PROPOSE}})).is_none());
    assert!(crate::bots_cli::done_line(&json!({})).contains("set up bots"));
}
